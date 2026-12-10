//! N-44 and N-50's development loop (PERCEPTION-D): the bathroom identity
//! rules tried on the development sets without the network on every run.
//! - `--n44-dev-detect SET` runs the model (`--models`, one) once per frame
//!   of a pinned development set and keeps each visit's detections
//!   (`vigil_perception_lab::detections`) under `--n44-dev-dir`, for P0's
//!   placement and the cell's. It resumes: a visit whose file reads back with
//!   the right header is not run again.
//! - `--n44-dev-replay SET --n44-dev-configs A,B,..` runs each named
//!   configuration (`dev_config`) over those detections through the product's
//!   tracking, identity rules, state filter and care engine
//!   (`run_configs_from`, as `run_configs` runs them), and reports what the
//!   set's registered scorer code reports for it: E-F and E-G their long-stay
//!   outcomes and `e2::classify`'s class of each failure; E-H, E2-C and E2-D
//!   F3's leaves (`leaf_retrain::leaves`, `e2::failing_leaves`); E2-B the
//!   door-leaf visits; E2-A the episode tally and the bathroom onsets; E2-E
//!   the long stays (`leaf_retrain::long_stay`); C2-F its long-stay outcomes
//!   with every failure classed as the C2 development plan's P.3 fixes it
//!   (`judge_c2`), and P.4's counts (`c2_section`); G-F and G-N, and any set
//!   replayed with the G development plan's candidates (`placement+g0`,
//!   `placement+g1`), every visit as that plan's P.3 reads it and its P.4
//!   bars against the reference (`g_section`, `g_set_bars`); G*, G1 with
//!   the truth oracle of each visit's births (`placement+gstar`, `g::GSTAR`);
//!   and the figure oracle, G1 with each frame's tracks by whom they are on
//!   by truth (`placement+gfig`, `g::GFIG`, and without its release
//!   `placement+gfig-norelease`), on every visit failing a bar the
//!   reference's holder on its deciding frames (the oracles only here,
//!   `replay_config`). With
//!   `--n44-dev-visits` it dumps those visits frame by frame around each
//!   failure (C2-F's around each marked frame on its own; with G's
//!   candidates around each one's first frame unlike the reference),
//!   every track the tracker holds included.
//!   With `--n44-dev-frames FILE` it writes every
//!   frame's output digest under each configuration (`frame_digests`): two
//!   builds compared frame for frame on the same detections.
//! - N-49: `--n44-dev-detect SET --n44-dev-decode k` makes the same
//!   detections decoded with exclusive keypoint peaks (candidate K) under
//!   `--n44-dev-k-dir`, on the frames the shipped cache ran, each frame
//!   compared with the shipped decoding (`Compared`); a configuration named
//!   `NAME+k` runs from them (`dev_config`), beside the shipped ones.
//!
//! Development data only (sets already scored once): it scores nothing
//! registered and decides nothing. A set is opened only if its scripts are
//! this commit's builder's and its frames.u8 has its pin's sha256.

use super::*;
use sha2::Digest;
use std::os::unix::fs::FileExt;
use vigil_core::state::PersonState;
use vigil_perception::decode::DecodeConfig;
use vigil_perception::IdentityConfig;
use vigil_perception_lab::c2;
use vigil_perception_lab::detections::{self, CachedFrame, Header};
use vigil_perception_lab::e2;
use vigil_perception_lab::e3::{self, E3Set};
use vigil_perception_lab::g::{self, GSet};

/// N-64's placement check in development (`+p`), m [D: a joint 1 m from its
/// own region's centre on the torso plane is not that person's; chosen
/// before any replay of the check, its distribution on the development sets
/// reported by `--n44-dev-placements`].
const DEV_JOINT_CHECK_M: f32 = 1.0;
/// The placement check's sensitivity table (`--n44-dev-placements`), m: the
/// fixed value and one either side; reported, never chosen from.
const SENSITIVITY_M: [f32; 3] = [0.8, 1.0, 1.2];

/// One condition of a development set: its pin, its cache and its visits.
pub(super) struct DevCond {
    pub(super) set: String,
    pub(super) condition: String,
    pub(super) dir: PathBuf,
    pub(super) episodes: Vec<Episode>,
    pub(super) pin: leaf_retrain::Pin,
    /// What the set's scorer reports (`Kind`).
    pub(super) kind: Kind,
    /// Part E's condition, for E2's sets (Part E's page scores them).
    pub(super) econd: Option<&'static leaf_retrain::Condition>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    /// E-F, E-G: one long stay each, its alert against the deadline.
    LongStay,
    /// E-H, E2-C, E2-D: F3's leaves of InBathroom.
    Leaves,
    /// E2-B: the door-leaf visit (entry, held, return).
    Visit,
    /// E2-A: episodes (falls, bed exits, agreement) and bathroom onsets.
    Episodes,
    /// E2-E: E.4 (d)'s long stays.
    PartELongStay,
    /// C2-F: one long stay each, its alert against the deadline, every
    /// failure classed as the C2 development plan's P.3 fixes it
    /// (`judge_c2`, `c2_section`).
    C2Stay,
    /// G-F: a fall with a carer, every visit classed as the G development
    /// plan's P.3 fixes it and its P.4 bars (F), (H), (K) and (L) judged
    /// (`g_section`). A visit fails here if the perceived state misses the fall.
    GFall,
    /// G-N: a carer kneeling beside a resident who has not fallen, classed as
    /// P.3 fixes it, and (N) judged. A visit fails here on any false Fall.
    GKneel,
}

/// The development sets by name, each condition with its pin.
pub(super) const SETS: [&str; 11] = ["E-F", "E-G", "E-H", "E2-A", "E2-B", "E2-C", "E2-D", "E2-E", vigil_perception_lab::c2::C2_NAME, g::GF_NAME, g::GN_NAME];

/// `name`'s conditions (E2 sets: every condition; the others: "as scripted").
pub(super) fn dev_conds(lab: &Lab, a: &Args, name: &str) -> Result<Vec<DevCond>, String> {
    let one = |pin: &leaf_retrain::Pin, dir: PathBuf, episodes: Vec<Episode>, kind: Kind| DevCond { set: name.into(), condition: pin.condition.clone(), dir, episodes, pin: pin.clone(), kind, econd: None };
    match name {
        "E-F" => {
            if a.part_e_smoke {
                return Err("--n44-dev: development sets only, not a smoke".into());
            }
            let (eps, _) = part_e2::ef_visits(lab, a)?;
            let pins = e2::pins();
            Ok(vec![one(e2::pin_for(&pins, "E-F", "as scripted")?, a.data.join(e2::ef_dir_name(false)), eps, Kind::LongStay)])
        }
        "E-G" | "E-H" => {
            let set = if name == "E-G" { E3Set::G } else { E3Set::H };
            let mut eps = e3::visits(lab, set)?;
            track_bodies(&mut eps);
            let pins = e3::pins();
            let kind = if set == E3Set::G { Kind::LongStay } else { Kind::Leaves };
            Ok(vec![one(e3::pin_for(&pins, set)?, a.data.join(set.dir_name()), eps, kind)])
        }
        // The C2 development set (the C2 development plan): refused until its pins row.
        vigil_perception_lab::c2::C2_NAME => {
            let pin = vigil_perception_lab::c2::pin()?;
            let mut eps = vigil_perception_lab::c2::visits(lab)?;
            track_bodies(&mut eps);
            Ok(vec![one(&pin, a.data.join(vigil_perception_lab::c2::C2_DIR), eps, Kind::C2Stay)])
        }
        // The G development sets (the G development plan's P.1): refused until their pins row; the visits as
        // their render tracks them (`part_g::visits`).
        g::GF_NAME | g::GN_NAME => {
            let (set, kind) = if name == g::GF_NAME { (GSet::F, Kind::GFall) } else { (GSet::N, Kind::GKneel) };
            let pin = g::pin(name)?;
            Ok(vec![one(&pin, a.data.join(set.dir_name()), part_g::visits(lab, set)?, kind)])
        }
        _ => {
            let set = match name {
                "E2-A" => Set::EA,
                "E2-B" => Set::EB,
                "E2-C" => Set::EC,
                "E2-D" => Set::ED,
                "E2-E" => Set::EE,
                o => return Err(format!("--n44-dev: no development set {o}; use one of {}", SETS.join(", "))),
            };
            if !a.part_e2 || a.part_e_smoke {
                return Err(format!("--n44-dev {name}: add --part-e2 (Part E2's registered sets, not a smoke)"));
            }
            let kind = match set {
                Set::EA => Kind::Episodes,
                Set::EB => Kind::Visit,
                Set::EE => Kind::PartELongStay,
                _ => Kind::Leaves,
            };
            let (base, _) = part_e::episodes(lab, a, set)?;
            let pins = e2::pins();
            leaf_retrain::conditions(set)
                .map(|c| Ok(DevCond { econd: Some(c), ..one(leaf_retrain::pin(&pins, c)?, part_e::dir(a, c), door_leaf::with_door(&base, c.door), kind) }))
                .collect()
        }
    }
}

impl DevCond {
    /// A file-name-safe tag of the condition.
    fn tag(&self) -> String {
        format!("{}_{}", self.set, self.condition).replace([' ', '\''], "_")
    }

    /// The cache checked before any model runs on it: the scripts are this
    /// commit's builder's, the frames are the pin's count, and frames.u8 has
    /// the pin's sha256 (read through once, not held).
    fn check(&self) -> Result<(), String> {
        let (_, total) = offsets_of(&self.episodes);
        let cached = self.cached_scripts()?;
        e2::check_pin(&self.pin, total, &self.frames_sha256()?, &vigil_perception_lab::cloud_file::sha256_hex(cached.as_bytes()))?;
        scripts_match(&cached, &door_leaf::scripts(&self.episodes)).map(|_| ())
    }

    fn cached_scripts(&self) -> Result<String, String> {
        let p = self.dir.join("scripts.tsv");
        std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))
    }

    /// The pin check, at most once per cache file: its sha256 is kept beside
    /// the detections (`pin-checked.json`) with the file's size and
    /// modification time, and taken from there while both are unchanged.
    fn check_once(&self, root: &Path) -> Result<(), String> {
        let p = self.dir.join("frames.u8");
        let meta = std::fs::metadata(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        let mtime = meta.modified().ok().and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
        let stamp = serde_json::json!({ "file": p.display().to_string(), "bytes": meta.len(), "mtimeNs": mtime.to_string(), "sha256": self.pin.sha256 });
        let marker = root.join(self.tag()).join("pin-checked.json");
        if std::fs::read_to_string(&marker).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()).as_ref() == Some(&stamp) {
            let (_, total) = offsets_of(&self.episodes);
            let cached = self.cached_scripts()?;
            e2::check_pin(&self.pin, total, &self.pin.sha256, &vigil_perception_lab::cloud_file::sha256_hex(cached.as_bytes()))?;
            return scripts_match(&cached, &door_leaf::scripts(&self.episodes)).map(|_| ());
        }
        self.check()?;
        std::fs::write(&marker, stamp.to_string()).map_err(|e| format!("{}: {e}", marker.display()))
    }

    fn frames_sha256(&self) -> Result<String, String> {
        let p = self.dir.join("frames.u8");
        let f = std::fs::File::open(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        let mut h = sha2::Sha256::new();
        let mut buf = vec![0u8; 64 << 20];
        let mut at = 0u64;
        loop {
            let n = f.read_at(&mut buf, at).map_err(|e| format!("{}: {e}", p.display()))?;
            if n == 0 {
                break;
            }
            h.update(&buf[..n]);
            at += n as u64;
        }
        Ok(format!("{:x}", h.finalize()))
    }

    fn visit_file(&self, root: &Path, k: usize) -> PathBuf {
        root.join(self.tag()).join(format!("{}.det", self.episodes[k].id))
    }
}

/// A cache's scripts.tsv against this commit's builder, line by line: the
/// same, or the same in every column but the layout's. B48 (4bb3180d) moved
/// the apartment's notch wall into the lab's layout after Part E2's sets were
/// rendered (7aee1e6f), so their layout digest is not this commit's; their
/// visits, truth (`labels`, `frames`) and camera variation are. The notch
/// wall is a wall without an opening: it is not in the room context the
/// perceiver reads (the bathroom door zone, the furniture) nor a room exit,
/// and the frames are the ones the camera saw. Returns whether the layout
/// column moved; any other difference is refused.
pub(super) fn scripts_match(cached: &str, built: &str) -> Result<bool, String> {
    if cached == built {
        return Ok(false);
    }
    let (a, b): (Vec<&str>, Vec<&str>) = (cached.lines().collect(), built.lines().collect());
    if a.len() != b.len() {
        return Err(format!("the scripts list {} visits, this commit's builder {}", a.len(), b.len()));
    }
    for (x, y) in a.iter().zip(&b) {
        let (cx, cy): (Vec<&str>, Vec<&str>) = (x.split('\t').collect(), y.split('\t').collect());
        let moved_layout_only = cx.len() == cy.len() && cx.iter().zip(&cy).all(|(p, q)| p == q || (p.starts_with("layout ") && q.starts_with("layout ")));
        if !moved_layout_only {
            return Err(format!("the scripts differ from this commit's builder beyond the layout digest: {x} / {y}"));
        }
    }
    Ok(true)
}

/// The placements a detections file holds, in order: P0's and the cell's,
/// both decoded by `decode`.
fn placements(h: f32, decode: DecodeConfig) -> [PerceptionConfig; 2] {
    [PerceptionConfig { decode, ..PerceptionConfig::p0() }, PerceptionConfig { decode, ..part_e2::cell(h) }]
}

/// A detections cache: where it is, the stature of its placements, and the
/// decoding its frames hold (`detections::decode_name`). The shipped
/// decoding's cache is under `--n44-dev-dir`; exclusive keypoint peaks'
/// (N-49's candidate K) under `--n44-dev-k-dir`.
#[derive(Clone, Debug)]
pub(super) struct Held {
    root: PathBuf,
    h: f32,
    decode: DecodeConfig,
}

impl Held {
    pub(super) fn of(a: &Args, decode: DecodeConfig) -> Result<Held, String> {
        let name = detections::decode_name(&decode)?;
        let root = match name {
            None => a.n44_dev_dir.clone().ok_or("the shipped decoding's detections: --n44-dev-dir")?,
            Some(_) => a.n44_dev_k_dir.clone().ok_or("exclusive keypoint peaks' detections: --n44-dev-k-dir")?,
        };
        Ok(Held { root, h: part_e::stature(a)?, decode })
    }

    /// The cache configuration `cfg` runs from.
    fn of_config(a: &Args, cfg: &PerceptionConfig) -> Result<Held, String> {
        Held::of(a, cfg.decode)
    }
}

/// `--n44-dev-decode` (detect): the shipped decoding by default, or `k`,
/// exclusive keypoint peaks (N-49's candidate K).
fn dev_decode(a: &Args) -> Result<DecodeConfig, String> {
    match a.n44_dev_decode.as_deref() {
        None => Ok(DecodeConfig::default()),
        Some("k") => Ok(DecodeConfig { exclusive_keypoints: true, ..DecodeConfig::default() }),
        Some(o) => Err(format!("--n44-dev-decode {o}: k (exclusive keypoint peaks) or none")),
    }
}

/// The visits `--n44-dev-visits` names (all with none), by index.
fn picked(a: &Args, c: &DevCond) -> Result<Vec<usize>, String> {
    match &a.n44_dev_visits {
        None => Ok((0..c.episodes.len()).collect()),
        Some(ids) => {
            let mine: Vec<usize> = ids.iter().filter_map(|id| c.episodes.iter().position(|e| &e.id == id)).collect();
            if mine.is_empty() && c.episodes.iter().all(|e| !ids.contains(&e.id)) {
                return Ok(Vec::new());
            }
            Ok(mine)
        }
    }
}

fn header(c: &DevCond, k: usize, frames_sha256: String, model_sha256: &str, held: &Held) -> Result<Header, String> {
    Ok(Header {
        set: c.set.clone(),
        condition: c.condition.clone(),
        visit: c.episodes[k].id.clone(),
        index: k,
        frames: c.episodes[k].frames.len(),
        frames_sha256,
        cache_sha256: c.pin.sha256.clone(),
        model_sha256: model_sha256.into(),
        placements: placements(held.h, held.decode).iter().map(|p| detections::placement_name(p.placement)).collect(),
        inferred: None,
        decode: detections::decode_name(&held.decode)?,
    })
}

/// A visit's file, read back, if it is this visit's from this model with
/// these placements and this decoding (its frames' own sha256 is checked
/// when it is made).
fn read_visit(c: &DevCond, held: &Held, k: usize, model_sha256: &str) -> Result<Vec<CachedFrame>, String> {
    read_visit_sha(c, held, k, model_sha256).map(|(f, _)| f)
}

/// `read_visit`, and the sha256 of the file's bytes (what its walker fits name).
fn read_visit_sha(c: &DevCond, held: &Held, k: usize, model_sha256: &str) -> Result<(Vec<CachedFrame>, String), String> {
    read_visit_full(c, held, k, model_sha256).map(|(_, f, sha)| (f, sha))
}

/// `read_visit_sha` with the file's header.
fn read_visit_full(c: &DevCond, held: &Held, k: usize, model_sha256: &str) -> Result<(Header, Vec<CachedFrame>, String), String> {
    let p = c.visit_file(&held.root, k);
    let bytes = std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?;
    let (got, frames) = detections::parse_file(&bytes).map_err(|e| format!("{}: {e}", p.display()))?;
    let want = Header { frames_sha256: got.frames_sha256.clone(), inferred: got.inferred.clone(), ..header(c, k, String::new(), model_sha256, held)? };
    if got != want {
        return Err(format!("{}: made from another visit, model, placement or decoding ({got:?})", p.display()));
    }
    Ok((got, frames, vigil_perception_lab::cloud_file::sha256_hex(&bytes)))
}

/// A visit's walker fits (`detections::parse_fits`), if its fits file is
/// the fits of its detections file `det_sha256`.
fn read_fits(c: &DevCond, held: &Held, k: usize, det_sha256: &str, frames: usize) -> Option<Vec<detections::FrameFits>> {
    let bytes = std::fs::read(c.visit_file(&held.root, k).with_extension("fits")).ok()?;
    detections::parse_fits(&bytes, det_sha256, frames).ok()
}

/// `--n44-dev-fits SET`: each visit's walker fits beside its detections
/// (`detections::fits_bytes`), made once by the perceiver's own join and
/// full search, so that a replay primes each configuration's walker memo
/// (`Perceiver::prime_walker_fits`) instead of searching per configuration.
/// It resumes: a visit whose fits read back is not made again.
pub(super) fn fits(lab: &Lab, a: &Args, name: &str) -> Result<(), String> {
    let held = Held::of(a, DecodeConfig::default())?;
    let [model] = &a.models[..] else { return Err("--n44-dev-fits --models M: one model".into()) };
    let model_sha = file_sha256(model);
    let h = part_e::stature(a)?;
    let scene = EpisodeScene::new(lab, model)?;
    for c in dev_conds(lab, a, name)? {
        let ks = picked(a, &c)?;
        let done = std::sync::atomic::AtomicUsize::new(0);
        ks.par_iter()
            .map(|&k| {
                let Ok((frames, sha)) = read_visit_sha(&c, &held, k, &model_sha) else { return Ok(()) };
                if read_fits(&c, &held, k, &sha, frames.len()).is_some() {
                    return Ok(());
                }
                let p = scene.perceivers(lab, &c.episodes[k], &[part_e2::cell(h)]).pop().expect("one");
                let mut out: Vec<detections::FrameFits> = Vec::with_capacity(frames.len());
                // The fit is a function of the region's cells (and the fixed setup): each searched once a visit.
                let mut known: std::collections::HashMap<Vec<usize>, Option<vigil_perception::walker::WalkerFit>> = Default::default();
                for f in &frames {
                    let regions = p.walker_regions(&f.decoded.walkers);
                    let fits: detections::FrameFits = regions
                        .iter()
                        .map(|r| {
                            let fit = *known.entry(r.cells.clone()).or_insert_with(|| p.walker_full_fit(r));
                            (r.cells.clone(), fit)
                        })
                        .collect();
                    out.push(fits);
                }
                let path = c.visit_file(&held.root, k).with_extension("fits");
                let tmp = path.with_extension("fits.partial");
                std::fs::write(&tmp, detections::fits_bytes(&sha, &out)?).map_err(|e| format!("{}: {e}", tmp.display()))?;
                std::fs::rename(&tmp, &path).map_err(|e| format!("{}: {e}", path.display()))?;
                let n = done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                eprintln!("{} {}: {} fits done ({n} of {}; load average {})", c.set, c.condition, c.episodes[k].id, ks.len(), load_average());
                Ok(())
            })
            .collect::<Result<Vec<()>, String>>()?;
    }
    Ok(())
}

/// A long stay's skipping run (`--n44-dev-skip`, E-F, E-G and C2-F only):
/// the frames run in full, and the probes' spacing and reach outside them.
pub(super) struct SkipPlan {
    full: Vec<[usize; 2]>,
}

/// Probe every this many frames of a long stay's empty middle (2 s), and run
/// this many frames either side of a probe that finds a person [D: a track
/// needs `CONFIRM_HITS` detections to be confirmed; a figure seen for 2 s
/// is met by a probe].
const SKIP_EVERY: usize = 10;
const SKIP_RADIUS: usize = 10;
/// Run in full: to this long after the true entry, from this long before the
/// companion first appears, and up to the long-stay deadline plus the late
/// bound plus this margin, s.
const SKIP_AFTER_ENTRY_S: f32 = 30.0;
const SKIP_BEFORE_COMPANION_S: f32 = 10.0;
const SKIP_PAST_LATE_S: f32 = 30.0;

/// The frames a long stay runs in full: the start of the visit to
/// `SKIP_AFTER_ENTRY_S` after the true entry, and from `SKIP_BEFORE_COMPANION_S`
/// before the companion's first frame to the deadline + `EF_LATE_AFTER_S` +
/// `SKIP_PAST_LATE_S` (after that no alert can change the visit's outcome).
fn skip_plan(c: &DevCond, e: &Episode) -> Result<SkipPlan, String> {
    if !matches!(c.kind, Kind::LongStay | Kind::C2Stay) {
        return Err(format!("--n44-dev-skip: {} is not a long-stay set", c.set));
    }
    let rate = RATE_HZ;
    let resident = |f: &vigil_contract::WorldFrame| f.people.iter().find(|q| q.role == vigil_core::state::Role::Resident).map(|q| q.truth_state);
    let entry = e.frames.iter().position(|f| resident(f) == Some(PersonState::InBathroom)).ok_or(format!("{}: no stay", e.id))?;
    let companion = (entry..e.frames.len()).find(|&i| e.frames[i].people.iter().any(|q| q.role != vigil_core::state::Role::Resident)).ok_or(format!("{}: no companion", e.id))?;
    let long = vigil_care::CareConfig::part_e_registered().long_bathroom_s;
    let s = |x: f32| (x * rate).round() as usize;
    let end = entry + s(long + e2::EF_LATE_AFTER_S + SKIP_PAST_LATE_S);
    Ok(SkipPlan { full: vec![[0, entry + s(SKIP_AFTER_ENTRY_S)], [companion.saturating_sub(s(SKIP_BEFORE_COMPANION_S)), end.min(e.frames.len())]] })
}

/// One visit's detections: every frame through the network, or with `skip`
/// the frames its plan runs (`detections::skip_mask`; the rest
/// `detections::empty_like`); the sha256 of the visit's frames, and the
/// frames run (None: all).
#[allow(clippy::type_complexity)]
fn detect_visit(lab: &Lab, scene: &EpisodeScene, file: &std::fs::File, offset: usize, e: &Episode, h: f32, skip: Option<&SkipPlan>) -> Result<(Vec<CachedFrame>, String, Option<Vec<[usize; 2]>>), String> {
    let ps = scene.perceivers(lab, e, &placements(h, DecodeConfig::default()));
    let n = e.frames.len();
    let run = |px: &[u8]| -> Result<CachedFrame, String> { cached_frame(e, &ps, &scene.model.run(px)?) };
    // Pass 1: every frame read (the sha256), the full ranges and the probes run.
    let first = skip.map(|s| detections::skip_mask(n, &s.full, SKIP_EVERY, &[], 0));
    let mut got: Vec<Option<CachedFrame>> = vec![None; n];
    let mut sha = sha2::Sha256::new();
    each_frame(file, offset, n, &e.id, &mut sha, |i, px| {
        if first.as_ref().is_none_or(|f| f[i]) {
            got[i] = Some(run(px)?);
        }
        Ok(())
    })?;
    let Some(plan) = skip else {
        return Ok((got.into_iter().map(|f| f.expect("every frame run")).collect(), format!("{:x}", sha.finalize()), None));
    };
    // Pass 2: around each probe that found a person.
    let found: Vec<usize> = (0..n).filter(|&i| got[i].as_ref().is_some_and(|f| !f.decoded.people.is_empty()) && !plan.full.iter().any(|r| (r[0]..r[1]).contains(&i))).collect();
    let mask = detections::skip_mask(n, &plan.full, SKIP_EVERY, &found, SKIP_RADIUS);
    let mut px = vec![0u8; PX];
    let todo: Vec<usize> = (0..n).filter(|&i| mask[i] && got[i].is_none()).collect();
    for i in todo {
        file.read_exact_at(&mut px, ((offset + i) * PX) as u64).map_err(|err| format!("{}: {err}", e.id))?;
        got[i] = Some(run(&px)?);
    }
    let mut frames: Vec<CachedFrame> = Vec::with_capacity(n);
    for g in got {
        let f = match g {
            Some(f) => f,
            None => detections::empty_like(frames.last().ok_or(format!("{}: its first frame was not run", e.id))?),
        };
        frames.push(f);
    }
    Ok((frames, format!("{:x}", sha.finalize()), Some(detections::ranges(&mask))))
}

/// One frame's cached detections (`CachedFrame`) from the network's outputs
/// under the perceivers `ps`, one per placement; refused if they decoded
/// the frame differently (the decoding reads no placement).
fn cached_frame(e: &Episode, ps: &[Perceiver], out: &vigil_perception::model::Outputs) -> Result<CachedFrame, String> {
    let d: Vec<vigil_perception::FrameDetections> = ps.iter().map(|p| p.detections(out)).collect();
    if d.iter().any(|x| x.decoded != d[0].decoded) {
        return Err(format!("{}: the placements decoded one frame differently", e.id));
    }
    Ok(CachedFrame { decoded: d[0].decoded.clone(), placed: d.into_iter().map(|x| (x.positions, x.placed)).collect() })
}

/// The `n` frames of a visit from frame `offset` of `file`, read in chunks
/// of 256 frames into `sha`, each handed to `each` with its index in the
/// visit, in order. `id` names the visit in a read error.
fn each_frame(file: &std::fs::File, offset: usize, n: usize, id: &str, sha: &mut sha2::Sha256, mut each: impl FnMut(usize, &[u8]) -> Result<(), String>) -> Result<(), String> {
    const CHUNK: usize = 256;
    let mut buf = vec![0u8; CHUNK * PX];
    for start in (0..n).step_by(CHUNK) {
        let m = CHUNK.min(n - start);
        let b = &mut buf[..m * PX];
        file.read_exact_at(b, ((offset + start) * PX) as u64).map_err(|err| format!("{id}: {err}"))?;
        sha.update(&*b);
        for (j, px) in b.chunks_exact(PX).enumerate() {
            each(start + j, px)?;
        }
    }
    Ok(())
}

/// How one visit's frames decoded with another decoding (`detect_other_visit`)
/// compare with the shipped decoding's, each frame the network ran on
/// counted by its people under the shipped decoding (none, one, two or
/// more). `identical`: the frame's encoded bytes (`detections::encode_frame`:
/// the decoded outputs and both placements' positions) the same under both.
/// `as_cached`: the shipped decoding of this build byte-identical to the
/// shipped cache's frame (made before the decoder changed).
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Compared {
    pub(super) decode: String,
    pub(super) det_sha256: String,
    pub(super) base_sha256: String,
    pub(super) frames_run: usize,
    pub(super) by_people: [usize; 3],
    pub(super) identical: [usize; 3],
    pub(super) as_cached: usize,
    /// Frames the shipped cache found no one on, taken from it and not run
    /// (`--n44-dev-occupied`).
    #[serde(default)]
    pub(super) copied_empty: usize,
}

impl Compared {
    fn add(&mut self, o: &Compared) {
        self.frames_run += o.frames_run;
        self.as_cached += o.as_cached;
        self.copied_empty += o.copied_empty;
        for i in 0..3 {
            self.by_people[i] += o.by_people[i];
            self.identical[i] += o.identical[i];
        }
    }
}

/// One visit's detections under the decoding `held.decode`, on the frames
/// the shipped cache's file `base` ran (its `inferred`; the rest
/// `detections::empty_like` as there), each frame's network outputs decoded
/// both ways and compared (`Compared`). With `occupied_only`
/// (`--n44-dev-occupied`), a frame the shipped cache found no one on is
/// the shipped cache's frame, not run (`Compared::copied_empty`): exclusive
/// peaks act between people only, and the furniture decodes alike. Refused
/// if the visit's frames are not the base's or the furniture decodes
/// differently (the base's walker fits then hold for these frames too).
#[allow(clippy::type_complexity)]
fn detect_other_visit(lab: &Lab, scene: &EpisodeScene, file: &std::fs::File, offset: usize, e: &Episode, held: &Held, base: &(Header, Vec<CachedFrame>, String), occupied_only: bool) -> Result<(Vec<CachedFrame>, String, Compared), String> {
    let (bh, bframes, bsha) = base;
    let shipped = scene.perceivers(lab, e, &placements(held.h, DecodeConfig::default()));
    let other = scene.perceivers(lab, e, &placements(held.h, held.decode));
    let n = e.frames.len();
    let mask: Vec<bool> = match &bh.inferred {
        None => vec![true; n],
        Some(r) => (0..n).map(|i| r.iter().any(|x| (x[0]..x[1]).contains(&i))).collect(),
    };
    let bytes = |f: &CachedFrame| -> Result<Vec<u8>, String> {
        let mut v = Vec::new();
        detections::encode_frame(&mut v, f)?;
        Ok(v)
    };
    let mut cmp = Compared { decode: detections::decode_name(&held.decode)?.unwrap_or_default(), base_sha256: bsha.clone(), ..Compared::default() };
    let mut frames: Vec<CachedFrame> = Vec::with_capacity(n);
    let mut sha = sha2::Sha256::new();
    each_frame(file, offset, n, &e.id, &mut sha, |i, px| {
        if !mask[i] {
            frames.push(detections::empty_like(frames.last().ok_or(format!("{}: its first frame was not run", e.id))?));
            return Ok(());
        }
        if occupied_only && bframes[i].decoded.people.is_empty() {
            // No one to decide a keypoint for: the shipped cache's frame (furniture alike).
            cmp.copied_empty += 1;
            frames.push(bframes[i].clone());
            return Ok(());
        }
        let out = scene.model.run(px)?;
        let (s, o) = (cached_frame(e, &shipped, &out)?, cached_frame(e, &other, &out)?);
        let (sd, od) = (&s.decoded, &o.decoded);
        if (&sd.walker, &sd.walkers, &sd.robot) != (&od.walker, &od.walkers, &od.robot) || sd.people.len() != od.people.len() {
            return Err(format!("{} frame {i}: the furniture or the people found differ between the decodings", e.id));
        }
        let class = sd.people.len().min(2);
        cmp.frames_run += 1;
        cmp.by_people[class] += 1;
        let sb = bytes(&s)?;
        cmp.identical[class] += usize::from(sb == bytes(&o)?);
        cmp.as_cached += usize::from(sb == bytes(&bframes[i])?);
        frames.push(o);
        Ok(())
    })?;
    let sha = format!("{:x}", sha.finalize());
    if sha != bh.frames_sha256 {
        return Err(format!("{}: the frames are not the shipped cache's", e.id));
    }
    Ok((frames, sha, cmp))
}

/// `--n44-dev-detect SET`: each visit's detections, one inference per frame.
/// With `--n44-dev-decode k`, under exclusive keypoint peaks into
/// `--n44-dev-k-dir`, on the frames the shipped cache (`--n44-dev-dir`) ran,
/// each visit's comparison with the shipped decoding beside it
/// (`<visit>.cmp.json`, `Compared`) and the shipped cache's walker fits
/// carried over (the furniture decodes the same).
/// SET may list sets, comma-separated: each in turn.
pub(super) fn detect(lab: &Lab, a: &Args, sets: &str) -> Result<(), String> {
    sets.split(',').try_for_each(|name| detect_set(lab, a, name))
}

fn detect_set(lab: &Lab, a: &Args, name: &str) -> Result<(), String> {
    let decode = dev_decode(a)?;
    if decode != DecodeConfig::default() {
        return detect_other(lab, a, name, decode);
    }
    let held = Held::of(a, decode)?;
    let root = held.root.clone();
    let [model] = &a.models[..] else { return Err("--n44-dev-detect --models M: one model".into()) };
    let model_sha = file_sha256(model);
    let h = part_e::stature(a)?;
    for c in dev_conds(lab, a, name)? {
        let ks = picked(a, &c)?;
        if ks.is_empty() {
            continue;
        }
        std::fs::create_dir_all(root.join(c.tag())).map_err(|e| e.to_string())?;
        c.check_once(&root)?;
        let todo: Vec<usize> = ks.into_iter().filter(|&k| read_visit(&c, &held, k, &model_sha).is_err()).collect();
        eprintln!("{} {}: pin checked; {} visit(s) to run (load average {})", c.set, c.condition, todo.len(), load_average());
        let (scene, offsets, file) = detection_input(lab, model, &c)?;
        let done = std::sync::atomic::AtomicUsize::new(0);
        todo.par_iter()
            .map(|&k| {
                let e = &c.episodes[k];
                let skip = if a.n44_dev_skip { Some(skip_plan(&c, e)?) } else { None };
                let (frames, sha, inferred) = detect_visit(lab, &scene, &file, offsets[k], e, h, skip.as_ref())?;
                let bytes = detections::file_bytes(&Header { inferred, ..header(&c, k, sha, &model_sha, &held)? }, &frames)?;
                let p = c.visit_file(&root, k);
                let tmp = p.with_extension("det.partial");
                std::fs::write(&tmp, &bytes).map_err(|err| format!("{}: {err}", tmp.display()))?;
                std::fs::rename(&tmp, &p).map_err(|err| format!("{}: {err}", p.display()))?;
                let n = done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                eprintln!("{} {}: {} done ({n} of {}; load average {})", c.set, c.condition, e.id, todo.len(), load_average());
                Ok(())
            })
            .collect::<Result<Vec<()>, String>>()?;
    }
    Ok(())
}

/// What a detection run of one condition reads: the scene with the model
/// `model`, each visit's first frame in the condition's frames.u8
/// (`offsets_of`), and that file.
fn detection_input(lab: &Lab, model: &Path, c: &DevCond) -> Result<(EpisodeScene, Vec<usize>, std::fs::File), String> {
    let scene = EpisodeScene::new(lab, model)?;
    let (offsets, _) = offsets_of(&c.episodes);
    let file = std::fs::File::open(c.dir.join("frames.u8")).map_err(|e| e.to_string())?;
    Ok((scene, offsets, file))
}

/// A file written whole or not at all (a `.partial` beside it, renamed).
fn write_whole(p: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut tmp = p.as_os_str().to_owned();
    tmp.push(".partial");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, bytes).map_err(|err| format!("{}: {err}", tmp.display()))?;
    std::fs::rename(&tmp, p).map_err(|err| format!("{}: {err}", p.display()))
}

/// A visit's comparison file beside its detections under another decoding.
fn cmp_file(c: &DevCond, held: &Held, k: usize) -> PathBuf {
    c.visit_file(&held.root, k).with_extension("cmp.json")
}

/// A visit's comparison (`Compared`), if it is the comparison of its
/// detections file `det_sha256`.
fn read_cmp(c: &DevCond, held: &Held, k: usize, det_sha256: &str) -> Option<Compared> {
    let t = std::fs::read_to_string(cmp_file(c, held, k)).ok()?;
    serde_json::from_str::<Compared>(&t).ok().filter(|x| x.det_sha256 == det_sha256)
}

/// `detect` under another decoding than the shipped one (`detect_other_visit`).
/// It resumes: a visit whose detections and comparison read back is not run again.
fn detect_other(lab: &Lab, a: &Args, name: &str, decode: DecodeConfig) -> Result<(), String> {
    let held = Held::of(a, decode)?;
    let base = Held::of(a, DecodeConfig::default())?;
    let [model] = &a.models[..] else { return Err("--n44-dev-detect --models M: one model".into()) };
    let model_sha = file_sha256(model);
    for c in dev_conds(lab, a, name)? {
        let ks = picked(a, &c)?;
        if ks.is_empty() {
            continue;
        }
        std::fs::create_dir_all(held.root.join(c.tag())).map_err(|e| e.to_string())?;
        c.check_once(&held.root)?;
        let done_already = |k: usize| read_visit_sha(&c, &held, k, &model_sha).ok().and_then(|(_, sha)| read_cmp(&c, &held, k, &sha)).is_some();
        let todo: Vec<usize> = ks.into_iter().filter(|&k| !done_already(k)).collect();
        eprintln!("{} {}: pin checked; {} visit(s) to run under {:?} (load average {})", c.set, c.condition, todo.len(), detections::decode_name(&decode)?, load_average());
        let (scene, offsets, file) = detection_input(lab, model, &c)?;
        let done = std::sync::atomic::AtomicUsize::new(0);
        todo.par_iter()
            .map(|&k| {
                let e = &c.episodes[k];
                let b = read_visit_full(&c, &base, k, &model_sha)?;
                let base_fits = read_fits(&c, &base, k, &b.2, b.1.len());
                let (frames, sha, mut cmp) = detect_other_visit(lab, &scene, &file, offsets[k], e, &held, &b, a.n44_dev_occupied)?;
                let bytes = detections::file_bytes(&Header { inferred: b.0.inferred.clone(), ..header(&c, k, sha, &model_sha, &held)? }, &frames)?;
                cmp.det_sha256 = vigil_perception_lab::cloud_file::sha256_hex(&bytes);
                let p = c.visit_file(&held.root, k);
                if let Some(f) = base_fits {
                    write_whole(&p.with_extension("fits"), &detections::fits_bytes(&cmp.det_sha256, &f)?)?;
                }
                write_whole(&p, &bytes)?;
                write_whole(&cmp_file(&c, &held, k), serde_json::to_string(&cmp).map_err(|e| e.to_string())?.as_bytes())?;
                let n = done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                eprintln!("{} {}: {} done ({n} of {}; {} frames run, identical by people {:?} of {:?}, shipped as cached {}; load average {})", c.set, c.condition, e.id, todo.len(), cmp.frames_run, cmp.identical, cmp.by_people, cmp.as_cached, load_average());
                Ok(())
            })
            .collect::<Result<Vec<()>, String>>()?;
    }
    Ok(())
}

/// The configurations the loop tries, by name. `p0`, `p1prime` (`n44_fix`)
/// and `cell` (Part E3's cell) are the references; every other name is a
/// candidate. Since Part E5's product row the shipped
/// `PerceptionConfig::default()` is `cell+p` (E5's R+P).
/// A name ending `+k` is the named configuration decoded with exclusive
/// keypoint peaks (N-49's candidate K), run from `--n44-dev-k-dir`.
/// The C2 development plan's candidates are `c1+a1` .. `c1+b4`
/// (`c2::with_rule`), its A2 `c1+p`, and a name of the configs module
/// (`configs::NAMES`, the shipped default `configs::default_name()` among
/// them) is that configuration. The G development plan's are
/// `placement+g0` and `placement+g1` (`g::with_rule`: the shipped default
/// with `IdentityConfig::floor_guard` G0 or G1).
pub(super) fn dev_config(name: &str, h: f32) -> Result<PerceptionConfig, String> {
    if let Some(base) = name.strip_suffix("+k") {
        let c = dev_config(base, h)?;
        return Ok(PerceptionConfig { decode: DecodeConfig { exclusive_keypoints: true, ..c.decode }, ..c });
    }
    // N-64 (PERCEPTION-D2): `+p` the placement check at `DEV_JOINT_CHECK_M`, `+pX` at X m.
    // The C2 development plan (P.5): `+a1`, `+b1`, `+b2`, `+b3`, `+b4` its rules at its values.
    // The G development plan (P.5): `+g0`, `+g1` its guards.
    if let Some((base, m)) = name.rsplit_once('+') {
        let c = dev_config(base, h)?;
        return match m {
            "p" => Ok(PerceptionConfig { joint_check_m: DEV_JOINT_CHECK_M, ..c }),
            p if p.starts_with('p') => p[1..].parse::<f32>().map(|x| PerceptionConfig { joint_check_m: x, ..c }).map_err(|e| format!("--n44-dev-configs {name}: {e}")),
            r if c2::RULES.contains(&r) => c2::with_rule(c, r).ok_or(format!("--n44-dev-configs {name}: no rule {r}")),
            r if g::RULES.contains(&r) => g::with_rule(c, r).ok_or(format!("--n44-dev-configs {name}: no guard {r}")),
            g::GSTAR => Err(format!("--n44-dev-configs {name}: G*'s oracle runs only in --n44-dev-replay (`replay_config`)")),
            g::GFIG | g::GFIG_NORELEASE => Err(format!("--n44-dev-configs {name}: the figure oracle runs only in --n44-dev-replay (`replay_config`)")),
            o => Err(format!("--n44-dev-configs {name}: no modifier +{o} (k, p, pX, {}, {})", c2::RULES.join(", "), g::RULES.join(", "))),
        };
    }
    Ok(match name {
        "p0" => PerceptionConfig::p0(),
        "p1prime" => vigil_perception::n44_fix(h),
        "cell" => part_e2::cell(h),
        "c1" => vigil_perception::companion_fix(h),
        o => match vigil_perception_lab::configs::by_name(o) {
            Some(c) => c,
            None => return candidate(o, h).ok_or(format!("--n44-dev-configs: no configuration {o}")),
        },
    })
}

/// A replay configuration's truth oracle (`replay_config`; vigil-perception's lab-oracle), which its replay
/// sets (`replay`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Oracle {
    /// G*'s: each visit's births (`g::oracle_of`), set before its first frame.
    Births,
    /// The figure oracle's: each frame's tracks by whom they are on (`g::figure_oracle`), set before every frame;
    /// `release` false for its sensitivity line (`g::GFIG_NORELEASE`).
    Figures { release: bool },
}

/// `--n44-dev-replay`'s configurations: each as `dev_config` names it; G* (`NAME+gstar`, `g::GSTAR`) and the
/// figure oracle (`NAME+gfig`, `g::GFIG`, and without its release `NAME+gfig-norelease`, `g::GFIG_NORELEASE`)
/// as NAME's with G*'s guard (`g::GSTAR_RULE`, G1) and the truth oracle their replay sets (`Oracle`, `replay`).
fn replay_config(name: &str, h: f32) -> Result<(PerceptionConfig, Option<Oracle>), String> {
    let oracles = [(g::GSTAR, Oracle::Births), (g::GFIG, Oracle::Figures { release: true }), (g::GFIG_NORELEASE, Oracle::Figures { release: false })];
    for (modifier, oracle) in oracles {
        if let Some(base) = name.strip_suffix(modifier).and_then(|b| b.strip_suffix('+')) {
            return Ok((g::with_rule(dev_config(base, h)?, g::GSTAR_RULE).ok_or("G*'s guard")?, Some(oracle)));
        }
    }
    Ok((dev_config(name, h)?, None))
}

/// The candidates: the cell with one identity rule changed.
/// - `comp:C/P/D/S/R/F`: the companion rule (`vigil_perception::CompanionRule`)
///   with clear_m C, place_m P, dwell_s D, still_m S, recent_s R and clear_frames F.
fn candidate(name: &str, h: f32) -> Option<PerceptionConfig> {
    let cell = part_e2::cell(h);
    let with = |identity: IdentityConfig| PerceptionConfig { identity, ..cell };
    let args = |prefix: &str| -> Option<Vec<f32>> { name.strip_prefix(prefix)?.split('/').map(|x| x.parse().ok()).collect() };
    // Timing only (not a candidate): the cell with the walker placed by its centroid, no fit.
    if name == "timing:nofit" {
        return Some(PerceptionConfig { walker: vigil_perception::WalkerConfig { estimator: vigil_perception::WalkerEstimator::Centroid, fit_memo: false, ..cell.walker }, ..cell });
    }
    if let Some(v) = args("comp:") {
        let [clear_m, place_m, dwell_s, still_m, recent_s, frames] = v[..] else { return None };
        return Some(with(IdentityConfig { companion: vigil_perception::CompanionRule { clear_m, place_m, dwell_s, still_m, recent_s, clear_frames: frames as u32 }, ..cell.identity }));
    }
    None
}

/// One condition's detections and visits, the configurations run over them.
pub(super) struct Replayed {
    pub(super) cond: DevCond,
    /// The visits run (all, or `--n44-dev-visits`), by index into `cond.episodes`.
    pub(super) ks: Vec<usize>,
    /// Each cache's frames (`caches`), per visit.
    pub(super) frames: Vec<Vec<Vec<CachedFrame>>>,
    pub(super) runs: Vec<ConfigRun>,
    /// Each visit's walker fits, where made (`--n44-dev-fits`; carried over
    /// to another decoding's cache, the furniture decoding alike).
    pub(super) fits: Vec<Option<Vec<detections::FrameFits>>>,
    /// Each configuration's cache (into `frames`) and placement in it.
    pub(super) var: Vec<(usize, usize)>,
    /// G*'s configurations (`replay`'s `oracle`): each visit's births, from which its truth oracle was made
    /// (`g::oracle_of`). None for every other configuration.
    pub(super) oracle: Vec<Option<Vec<Vec<g::Birth>>>>,
    /// The figure oracle's configurations (`Oracle::Figures`): its release, and each visit's tracks on every frame
    /// by whom they are on (`g::TrackOn`), from which each frame's oracle was made (`g::figure_oracle`). None for
    /// every other configuration.
    #[allow(clippy::type_complexity)]
    pub(super) figures: Vec<Option<(bool, Vec<Vec<Vec<g::TrackOn>>>)>>,
}

/// Each configuration's placement among the file's (refused if it has none,
/// or a decoding no cache holds, `detections::decode_name`).
fn variant_of(cfg: &PerceptionConfig, h: f32) -> Result<usize, String> {
    let names = placements(h, cfg.decode).map(|p| detections::placement_name(p.placement));
    detections::decode_name(&cfg.decode)?;
    names.iter().position(|n| *n == detections::placement_name(cfg.placement)).ok_or(format!("placement {:?}: the detections hold {names:?}", cfg.placement))
}

/// The caches the configurations run from (one per decoding, in order of
/// first use) and each configuration's cache and placement in it.
#[allow(clippy::type_complexity)]
fn caches(a: &Args, configs: &[PerceptionConfig]) -> Result<(Vec<Held>, Vec<(usize, usize)>), String> {
    let h = part_e::stature(a)?;
    let mut held: Vec<Held> = Vec::new();
    let mut var = Vec::new();
    for c in configs {
        let v = variant_of(c, h)?;
        let i = match held.iter().position(|x| x.decode == c.decode) {
            Some(i) => i,
            None => {
                held.push(Held::of_config(a, c)?);
                held.len() - 1
            }
        };
        var.push((i, v));
    }
    Ok((held, var))
}

/// Each condition of set `name` replayed under `configs` (`run_configs_from`). A configuration that `oracle` gives
/// G*'s (`Oracle::Births`, `replay_config`; `oracle` empty: none) has each visit's perceiver given, before its
/// first frame, the truth oracle (`g::oracle_of`) of the visit's births, recorded by `oracle_births` from the visit
/// replayed on its own under that configuration without it. One it gives the figure oracle's (`Oracle::Figures`)
/// has it given, before every frame, that frame's oracle (`g::figure_oracle`) from the frame's tracks by whom they
/// are on, recorded likewise by `oracle_tracks` (once for configurations alike in both configuration and placement).
pub(super) fn replay(lab: &Lab, a: &Args, name: &str, configs: &[PerceptionConfig], oracle: &[Option<Oracle>], model: &Path) -> Result<Vec<Replayed>, String> {
    let model_sha = file_sha256(model);
    let (held, var) = caches(a, configs)?;
    let clock = std::time::Instant::now();
    let scene = EpisodeScene::new(lab, model)?;
    let mut out = Vec::new();
    for c in dev_conds(lab, a, name)? {
        let ks = picked(a, &c)?;
        if ks.is_empty() {
            continue;
        }
        eprintln!("{} {}: visits built at {:.1} s", c.set, c.condition, clock.elapsed().as_secs_f32());
        let mut frames: Vec<Vec<Vec<CachedFrame>>> = Vec::new();
        let mut fits: Vec<Option<Vec<detections::FrameFits>>> = vec![None; ks.len()];
        for x in &held {
            let read: Vec<(Vec<CachedFrame>, String)> = ks.par_iter().map(|&k| read_visit_sha(&c, x, k, &model_sha)).collect::<Result<_, _>>()?;
            for (j, (&k, (f, sha))) in ks.iter().zip(&read).enumerate() {
                if fits[j].is_none() {
                    fits[j] = read_fits(&c, x, k, sha, f.len());
                }
            }
            frames.push(read.into_iter().map(|(f, _)| f).collect());
        }
        eprintln!("{} {}: {} visits read from {} cache(s) at {:.1} s, {} with walker fits", c.set, c.condition, ks.len(), held.len(), clock.elapsed().as_secs_f32(), fits.iter().filter(|x| x.is_some()).count());
        let episodes: Vec<Episode> = ks.iter().map(|&k| c.episodes[k].clone()).collect();
        let births: Vec<Option<Vec<Vec<g::Birth>>>> = (0..configs.len())
            .map(|x| {
                let (ci, v) = var[x];
                let on = oracle.get(x).copied().flatten() == Some(Oracle::Births);
                on.then(|| (0..ks.len()).into_par_iter().map(|j| oracle_births(lab, &scene, &episodes[j], &frames[ci][j], fits[j].as_deref(), configs[x], v)).collect::<Result<Vec<_>, String>>()).transpose()
            })
            .collect::<Result<_, String>>()?;
        if births.iter().any(Option::is_some) {
            eprintln!("{} {}: G*'s births recorded at {:.1} s", c.set, c.condition, clock.elapsed().as_secs_f32());
        }
        #[allow(clippy::type_complexity)]
        let mut tracks: Vec<Option<(bool, Vec<Vec<Vec<g::TrackOn>>>)>> = Vec::with_capacity(configs.len());
        for x in 0..configs.len() {
            let Some(Some(Oracle::Figures { release })) = oracle.get(x) else {
                tracks.push(None);
                continue;
            };
            let alike = (0..x).find(|&y| matches!(oracle.get(y), Some(Some(Oracle::Figures { .. }))) && configs[y] == configs[x] && var[y] == var[x]);
            let table = match alike.and_then(|y| tracks[y].as_ref()) {
                Some((_, t)) => t.clone(),
                None => {
                    let (ci, v) = var[x];
                    (0..ks.len()).into_par_iter().map(|j| oracle_tracks(lab, &scene, &episodes[j], &frames[ci][j], fits[j].as_deref(), configs[x], v)).collect::<Result<Vec<_>, String>>()?
                }
            };
            tracks.push(Some((*release, table)));
        }
        if tracks.iter().any(Option::is_some) {
            eprintln!("{} {}: the figure oracle's tracks recorded at {:.1} s", c.set, c.condition, clock.elapsed().as_secs_f32());
        }
        // With a visit's walker fits, each configuration's walker memo is primed with the frame's fits.
        let source = |k: usize, i: usize, ps: &mut [Perceiver]| -> Result<Vec<vigil_perception::FrameDetections>, String> {
            if i == 0 {
                for (p, b) in ps.iter_mut().zip(&births) {
                    if let Some(b) = b {
                        p.set_birth_oracle(g::oracle_of(&b[k]));
                    }
                }
            }
            // The figure oracle: frame i's, before frame i.
            for (p, t) in ps.iter_mut().zip(&tracks) {
                if let Some((release, t)) = t {
                    p.set_birth_oracle(g::figure_oracle(t[k].get(i).ok_or(format!("{}: no tracks for frame {i}", episodes[k].id))?, *release));
                }
            }
            if let Some(f) = fits.get(k).and_then(|x| x.as_ref()).and_then(|v| v.get(i)) {
                for p in ps.iter_mut() {
                    p.prime_walker_fits(f.clone());
                }
            }
            // The placement check (`Perceiver::check_placements`) reads the cached decoding: each configuration's own.
            var.iter()
                .enumerate()
                .map(|(c, &(ci, v))| {
                    let mut d = frames[ci][k].get(i).and_then(|f| f.detections(v)).ok_or(format!("{}: no frame {i}", episodes[k].id))?;
                    ps[c].check_placements(&mut d);
                    Ok(d)
                })
                .collect()
        };
        let runs = run_configs_from(lab, &scene, &episodes, configs, &source)?;
        eprintln!("{} {}: replayed at {:.1} s", c.set, c.condition, clock.elapsed().as_secs_f32());
        out.push(Replayed { cond: c, ks, frames, runs, fits, var: var.clone(), oracle: births, figures: tracks });
    }
    Ok(out)
}

fn inside(s: &Option<PersonState>) -> bool {
    *s == Some(PersonState::InBathroom)
}

/// The true stay of a visit's run: [entry, exit).
fn stay(r: &EpisodeRun) -> Option<(usize, usize)> {
    let entry = r.truth.iter().position(inside)?;
    let exit = (entry..r.truth.len()).find(|&i| !inside(&r.truth[i])).unwrap_or(r.truth.len());
    Some((entry, exit))
}

/// The return: the care engine's first leave of InBathroom at or after the
/// true exit, s after it, and whether the person taken for the resident on
/// that frame is within `SAME_PERSON_M` of her (`gap`, `door_leaf::resident_gaps`).
/// None: InBathroom held at the true exit and never left after it, or not
/// InBathroom at the exit.
fn return_after(t: &[f32], r: &EpisodeRun, gap: &[Option<f32>]) -> Option<(f32, bool)> {
    match vigil_perception_lab::e4::return_of(t, &r.truth, &r.confirmed, gap).ok()? {
        vigil_perception_lab::e4::Return::Left { after_s, hers } => Some((after_s, hers)),
        _ => None,
    }
}

/// After the true exit: the frames the identity is on a figure more than
/// `SAME_PERSON_M` from her (someone else flagged as the resident), and on
/// no one; and every alert of the run as kind@frame.
fn after_exit(r: &EpisodeRun, gap: &[Option<f32>]) -> String {
    let exit = stay(r).map_or(r.truth.len(), |(_, x)| x);
    let other = (exit..gap.len()).filter(|&i| gap[i].is_some_and(|g| g > vigil_perception_lab::metrics::SAME_PERSON_M)).count();
    let nobody = (exit..gap.len()).filter(|&i| gap[i].is_none()).count();
    let alerts: Vec<String> = r.alerts.iter().map(|(i, al)| format!("{:?}@{i}", al.kind)).collect();
    format!("after the exit the identity on another figure {other} frames, on no one {nobody}; alerts [{}]", alerts.join(" "))
}

/// One C2-F visit under one configuration, as the C2 development plan's P.3
/// reads it (`judge_c2`).
#[derive(Clone, Debug)]
pub(super) struct C2Judged {
    /// Its long-stay outcome (E4.3 (I1)'s reading): it fails if missed or late.
    outcome: e2::LongStayOutcome,
    /// The class of a failing visit (`c2::Class`), and the frame
    /// `e2::classify_shipped` classes it at.
    class: Option<(c2::Class, Option<usize>)>,
    /// The return as Part E4 reports it.
    ret: vigil_perception_lab::e4::Return,
    /// LongBathroomStay alerts outside the true stay (`c2::alerts_outside`).
    outside: usize,
    /// The frames its dumps centre on: the classed frame; for Other (a),
    /// which has none, the true entry and the perceiver's first InBathroom
    /// or OutOfView from it (the gone rule's decision).
    marks: Vec<usize>,
}

/// P.3 on one C2-F visit: `e2::long_stay_outcome` against the deadline;
/// a failing visit classed by `e2::classify_shipped` (`door`, the bathroom
/// door zone's distance, and `door_m`, the configuration's own
/// `bathroom_door_m`, as the state filter reads them), Other (b) with its
/// sub-case (`c2::Class::of`); the return (`e4::return_of`); and the
/// LongBathroomStay alerts outside the stay.
fn judge_c2(e: &Episode, r: &EpisodeRun, door: &dyn Fn([f32; 2]) -> f32, door_m: f32) -> Result<C2Judged, String> {
    let t: Vec<f32> = e.frames.iter().map(|f| f.t).collect();
    let (views, _) = part_e2::views_of(e, r);
    let long = vigil_care::CareConfig::part_e_registered().long_bathroom_s;
    let inside_truth: Vec<bool> = r.truth.iter().map(inside).collect();
    let raised = part_e2::long_stay_frames(r);
    let outcome = e2::long_stay_outcome(&t, &inside_truth, &raised, long).map_err(|w| format!("{}: {w}", e.id))?;
    let (entry, exit) = stay(r).ok_or(format!("{}: no stay", e.id))?;
    let class = if outcome.fails() {
        let (m, cause, at) = e2::classify_shipped(&views, &t, &r.states, &r.confirmed, &raised, entry, exit, door_m, door).map_err(|w| format!("{}: {w}", e.id))?;
        Some((c2::Class::of(m, cause, at, &views, entry), at))
    } else {
        None
    };
    let gap = door_leaf::resident_gaps(e, &r.seen())?;
    let ret = vigil_perception_lab::e4::return_of(&t, &r.truth, &r.confirmed, &gap).map_err(|w| format!("{}: {w}", e.id))?;
    let first_gone = (entry..r.states.len()).find(|&i| matches!(r.states[i], PersonState::InBathroom | PersonState::OutOfView));
    let marks = match class {
        Some((_, Some(at))) => vec![at],
        Some((_, None)) => [entry].into_iter().chain(first_gone).collect(),
        None => Vec::new(),
    };
    Ok(C2Judged { outcome, class, ret, outside: c2::alerts_outside(&raised, entry, exit.min(r.truth.len() - 1)), marks })
}

/// Per visit of one configuration: whether it fails the set's measure, and
/// a one-line account (with frames to dump around). C2-F's visits
/// (`Kind::C2Stay`) read the bathroom door zone through `door` and the
/// configuration's `bathroom_door_m` (`judge_c2`).
fn judge(kind: Kind, e: &Episode, r: &EpisodeRun, door: &dyn Fn([f32; 2]) -> f32, door_m: f32) -> Result<(bool, String, Vec<usize>), String> {
    let t: Vec<f32> = e.frames.iter().map(|f| f.t).collect();
    let (views, leave) = part_e2::views_of(e, r);
    Ok(match kind {
        Kind::C2Stay => {
            let j = judge_c2(e, r, door, door_m)?;
            let o = &j.outcome;
            let gap = door_leaf::resident_gaps(e, &r.seen())?;
            let what = format!(
                "missed {} late {} early {} delay {:?} class {}; return {:?}; LongBathroomStay outside the stay {}; {}",
                o.missed,
                o.late,
                o.early,
                o.delay_s,
                j.class.map_or("-".into(), |(c, at)| format!("{} at frame {}", c.name(), at.map_or("none".into(), |f| f.to_string()))),
                j.ret,
                j.outside,
                after_exit(r, &gap)
            );
            (o.fails(), what, j.marks)
        }
        Kind::LongStay => {
            let long = vigil_care::CareConfig::part_e_registered().long_bathroom_s;
            let inside_truth: Vec<bool> = r.truth.iter().map(inside).collect();
            let o = e2::long_stay_outcome(&t, &inside_truth, &part_e2::long_stay_frames(r), long).map_err(|w| format!("{}: {w}", e.id))?;
            let (entry, exit) = stay(r).ok_or(format!("{}: no stay", e.id))?;
            let class = leave.map_or(e2::Mechanism::Other, |l| e2::classify(&views, entry, exit, l));
            let gap = door_leaf::resident_gaps(e, &r.seen())?;
            let ret = return_after(&t, r, &gap);
            let what = format!(
                "missed {} late {} early {} false {} delay {:?} first leave {:?} class {class:?}; return {}; {}",
                o.missed,
                o.late,
                o.early,
                o.false_alerts,
                o.delay_s,
                leave,
                ret.map_or("never".into(), |(dt, ok)| format!("{dt:.1} s after the true exit, identity {}", if ok { "hers" } else { "not hers" })),
                after_exit(r, &gap)
            );
            (o.fails(), what, leave.into_iter().chain([exit]).collect())
        }
        Kind::Leaves => {
            let gap = door_leaf::resident_gaps(e, &r.seen())?;
            let fl = e2::failing_leaves(&views, &r.truth, &r.confirmed, &gap).map_err(|w| format!("{}: {w}", e.id))?;
            let l = leaf_retrain::leaves(e, &r.truth, &r.confirmed, &r.seen())?;
            let ret = return_after(&t, r, &gap);
            let what = format!(
                "leaves {} wrong {} premature {}; return {}; {}: {}",
                l.leaves,
                l.wrong,
                l.premature,
                ret.map_or("never".into(), |(dt, ok)| format!("{dt:.1} s after the true exit, identity {}", if ok { "hers" } else { "not hers" })),
                after_exit(r, &gap),
                fl.iter().map(|x| format!("frame {} wrong {} premature {} class {:?}", x.frame, x.wrong, x.premature, x.class)).collect::<Vec<_>>().join("; ")
            );
            // Dumped around each failing leave and around the true exit.
            let at = fl.iter().map(|x| x.frame).chain(stay(r).map(|(_, x)| x)).collect();
            (!fl.is_empty(), what, at)
        }
        Kind::Visit => {
            let v = door_leaf::visit_of(e, &r.truth, &r.confirmed, &r.seen())?;
            let what = format!("entry {} held {} returned {} (left {} identity {}) entry after {:?} return after {:?}", v.entry, v.held, v.returned(), v.left, v.identity, v.entry_after_s, v.return_after_s);
            let at: Vec<usize> = stay(r).map(|(a, b)| vec![a, b]).unwrap_or_default();
            (!(v.entry && v.held && v.returned()), what, at)
        }
        Kind::PartELongStay => {
            let raised = part_e2::long_stay_frames(r);
            let l = leaf_retrain::long_stay(&t, &r.truth, &r.confirmed, &raised).map_err(|w| format!("{}: {w}", e.id))?;
            let what = format!("entry {} timer {} since {:?} past {:?}", l.entry, l.timer, l.since_after_entry_s, l.alert_past_timer_s);
            (!(l.entry && l.timer), what, leave.into_iter().collect())
        }
        Kind::Episodes => {
            let x = &r.tally;
            let onsets = (1..r.confirmed.len()).filter(|&i| inside(&r.confirmed[i]) && !inside(&r.confirmed[i - 1])).count();
            let longs = part_e2::long_stay_frames(r).len();
            let what = format!("falls {}/{} false falls {} exits {}/{} false exits {} false without aid {} agree {}/{} bathroom onsets {onsets} long stays {longs}", x.falls_detected, x.falls, x.false_falls, x.exits_detected, x.true_exits, x.false_exits, x.false_without_aid, x.agree, x.frames);
            (false, what, Vec::new())
        }
        // The G sets: the fall and the false Falls here; P.3's classes and P.4's bars in `g_section`.
        Kind::GFall | Kind::GKneel => {
            let x = &r.tally;
            let falls: Vec<(usize, f32)> = r.alerts.iter().filter(|(_, al)| al.kind == vigil_core::care::EventKind::Fall).map(|(i, _)| (*i, t[*i])).collect();
            let after = e.fall_t.and_then(|ft| falls.iter().find(|(_, s)| *s >= ft - fall::EARLY_S).map(|(_, s)| s - ft));
            let care = care_false(e, r);
            let what = format!(
                "falls {}/{} time to detect {:?} s, the care engine's first Fall alarm {:?} s after the fall; false falls {} care Fall alarms with no fall {} (Fall alarms at frames {:?})",
                x.falls_detected,
                x.falls,
                x.time_to_detect_s.first(),
                after,
                x.false_falls,
                care,
                falls.iter().map(|f| f.0).collect::<Vec<_>>()
            );
            let fails = if kind == Kind::GFall { x.falls_detected < x.falls } else { x.false_falls > 0 || care > 0 };
            let at = e.fall_t.and_then(|ft| t.iter().position(|&s| s >= ft - 1e-3));
            (fails, what, at.into_iter().chain(falls.iter().map(|f| f.0)).collect())
        }
    })
}

/// The care engine's Fall alarms with no fall on one visit (`care_false_falls`, the count E5's bars read).
fn care_false(e: &Episode, r: &EpisodeRun) -> usize {
    care_false_falls(std::slice::from_ref(e), &ConfigRun { outcomes: Vec::new(), tally: r.tally.clone(), episodes: vec![r.clone()] })
}

/// Frame `i` of a visit's cached detections through `p` at time `t`, as
/// the replays run it: the frame's walker fits primed when `fits` has them,
/// its detections under placement `v`, the placement check
/// (`Perceiver::check_placements`), then `perceive_detections`. The checked
/// detections and the frame perceived.
fn replay_frame(p: &mut Perceiver, frames: &[CachedFrame], fits: Option<&[detections::FrameFits]>, v: usize, i: usize, t: f32) -> Result<(vigil_perception::FrameDetections, vigil_contract::PerceptionFrame), String> {
    if let Some(f) = fits.and_then(|x| x.get(i)) {
        p.prime_walker_fits(f.clone());
    }
    let mut d = frames[i].detections(v).ok_or("no placement")?;
    p.check_placements(&mut d);
    let pf = p.perceive_detections(t, &d);
    Ok((d, pf))
}

/// The frames around `at` of one visit replayed under `cfg`, every track
/// the tracker holds (`Perceiver::tracks`) and every reported person.
#[allow(clippy::too_many_arguments)]
fn dump(lab: &Lab, scene: &EpisodeScene, e: &Episode, frames: &[CachedFrame], fits: Option<&[detections::FrameFits]>, cfg: PerceptionConfig, v: usize, at: &[usize], before: usize, after: usize) -> Result<String, String> {
    let room = &scene.room;
    let exits = room_exits(&e.layout, lab.stage.places.standing_at_bed);
    let to_exit = |p: [f32; 2]| exits.iter().map(|x| (x[0] - p[0]).hypot(x[1] - p[1])).fold(f32::INFINITY, f32::min);
    let mut p = scene.perceivers(lab, e, &[cfg]).pop().expect("one");
    let mut care = vigil_care::CareEngine::new(vigil_care::CareConfig::part_e_registered());
    let show: std::collections::BTreeSet<usize> = at.iter().flat_map(|&a| a.saturating_sub(before)..=(a + after).min(e.frames.len() - 1)).collect();
    let fmt = |q: [f32; 2]| format!("({:.2},{:.2})", q[0], q[1]);
    let mut s = String::new();
    for (i, f) in e.frames.iter().enumerate() {
        let (d, pf) = replay_frame(&mut p, frames, fits, v, i, f.t)?;
        care.observe(&vigil_care::Observation { t: vigil_care::MonoS::from_f32(f.t), clock_s: EPISODE_CLOCK_S + f.t, state: pf.resident_state, aid_distance_m: p.aid_distance_m(), aid_distance_bound_m: p.aid_distance_bound_m() });
        if !show.contains(&i) {
            continue;
        }
        let truth: Vec<String> = f.people.iter().map(|q| format!("{}{}{:?} {} door {:.2}", q.id, if q.role == vigil_core::state::Role::Resident { "(R)" } else { "" }, q.truth_state, fmt(q.position), room.dist_to_bathroom_door(q.position))).collect();
        let dets: Vec<String> = d.decoded.people.iter().zip(&d.positions).map(|(x, pos)| format!("{:?}{:.2} c({:.0},{:.0}) n{} {}", x.posture, x.posture_confidence, x.region.centroid_px[0], x.region.centroid_px[1], x.region.cells.len(), pos.map_or("-".into(), fmt))).collect();
        let tracks: Vec<String> = p
            .tracks()
            .iter()
            .map(|tr| {
                format!(
                    "#{}{} h{} m{} born {:.1} at {} door {} exit {} now {} door {}{}",
                    tr.id,
                    if Some(tr.id) == p.resident_track() { "(R)" } else { "" },
                    tr.hits,
                    tr.misses,
                    tr.first_t,
                    tr.first_position.map_or("-".into(), fmt),
                    tr.first_position.map_or("-".into(), |q| format!("{:.2}", room.dist_to_bathroom_door(q))),
                    tr.first_position.map_or("-".into(), |q| format!("{:.2}", to_exit(q))),
                    tr.position.map_or("-".into(), fmt),
                    tr.position.map_or("-".into(), |q| format!("{:.2}", room.dist_to_bathroom_door(q))),
                    if pf.people.iter().any(|q| q.track_id == tr.id) { " rep" } else { "" },
                )
            })
            .collect();
        let _ = writeln!(s, "  {i} t {:.1} perceived {:?} confirmed {:?}\n    truth [{}]\n    dets [{}]\n    tracks [{}]", f.t, pf.resident_state, care.confirmed_state(), truth.join("; "), dets.join("; "), tracks.join("; "));
    }
    Ok(s)
}

/// One frame's output as `--n44-dev-frames` digests it: the perceived frame
/// (each reported person's track, role, box, keypoints, posture, position and
/// aid; the walker; the robot; the resident's state and its confidence), the
/// aid's distance from the bed and its bound, and the care engine's
/// confirmed state and the alerts it raised on the frame, in their Debug
/// forms (each f32 in its shortest round-trip digits).
fn frame_digest(pf: &vigil_contract::PerceptionFrame, aid: (Option<f32>, Option<f32>), confirmed: Option<PersonState>, alerts: &[vigil_care::Alert]) -> String {
    sha256_hex(format!("{pf:?} aid {aid:?} confirmed {confirmed:?} alerts {alerts:?}").as_bytes())
}

/// One visit's frame digests under `cfg` (`frame_digest`), the visit
/// replayed on its own as `dump` replays it (`replay_frame`: the cached
/// detections of placement `v`, the walker memo primed from the visit's
/// fits, the placement check).
fn visit_digests(lab: &Lab, scene: &EpisodeScene, e: &Episode, cached: &[CachedFrame], fits: Option<&[detections::FrameFits]>, cfg: PerceptionConfig, v: usize) -> Result<Vec<String>, String> {
    if cached.len() != e.frames.len() {
        return Err(format!("{}: {} cached frames for {}", e.id, cached.len(), e.frames.len()));
    }
    let mut perceiver = scene.perceivers(lab, e, &[cfg]).pop().ok_or("no perceiver")?;
    let mut engine = vigil_care::CareEngine::new(vigil_care::CareConfig::part_e_registered());
    let mut out = Vec::with_capacity(cached.len());
    for (i, wf) in e.frames.iter().enumerate() {
        let (_, pf) = replay_frame(&mut perceiver, cached, fits, v, i, wf.t).map_err(|w| format!("{}: frame {i}: {w}", e.id))?;
        let aid = (perceiver.aid_distance_m(), perceiver.aid_distance_bound_m());
        let observed = vigil_care::Observation { t: vigil_care::MonoS::from_f32(wf.t), clock_s: EPISODE_CLOCK_S + wf.t, state: pf.resident_state, aid_distance_m: aid.0, aid_distance_bound_m: aid.1 };
        let alerts = engine.observe(&observed);
        out.push(frame_digest(&pf, aid, engine.confirmed_state(), &alerts));
    }
    Ok(out)
}

/// `--n44-dev-frames FILE` with `--n44-dev-replay`: each replayed visit run
/// again under each configuration (`visit_digests`), and one line per frame
/// and configuration written to FILE, the configurations in turn: set,
/// condition, visit, configuration, frame and the frame's digest. Two builds
/// that write the same lines made the same output of every frame. Returns,
/// per configuration, its frames, how many of them differ from the first
/// configuration's on the same frame, and the sha256 of its own lines.
fn frame_digests(lab: &Lab, scene: &EpisodeScene, done: &[Replayed], configs: &[PerceptionConfig], names: &[String], path: &Path) -> Result<Vec<(usize, usize, String)>, String> {
    use std::io::Write as _;
    // Per set condition, per visit, per configuration (its cache and placement, `Replayed::var`): each frame's digest.
    let mut all: Vec<Vec<Vec<Vec<String>>>> = Vec::new();
    for r in done {
        let visits = r.ks.par_iter().enumerate().map(|(j, &k)| configs.iter().zip(&r.var).map(|(c, &(ci, v))| visit_digests(lab, scene, &r.cond.episodes[k], &r.frames[ci][j], r.fits[j].as_deref(), *c, v)).collect::<Result<Vec<_>, String>>());
        all.push(visits.collect::<Result<_, String>>()?);
    }
    let file = std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut w = std::io::BufWriter::new(file);
    let mut summary = Vec::new();
    for (c, name) in names.iter().enumerate() {
        let (mut frames, mut unlike, mut hasher) = (0usize, 0usize, sha2::Sha256::new());
        for (r, visits) in done.iter().zip(&all) {
            for (j, per_config) in visits.iter().enumerate() {
                let id = &r.cond.episodes[r.ks[j]].id;
                frames += per_config[c].len();
                unlike += per_config[c].iter().zip(&per_config[0]).filter(|(x, y)| x != y).count();
                for (i, d) in per_config[c].iter().enumerate() {
                    let line = format!("{}\t{}\t{id}\t{name}\t{i}\t{d}\n", r.cond.set, r.cond.condition);
                    hasher.update(line.as_bytes());
                    w.write_all(line.as_bytes()).map_err(|e| format!("{}: {e}", path.display()))?;
                }
            }
        }
        summary.push((frames, unlike, format!("{:x}", hasher.finalize())));
    }
    w.flush().map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(summary)
}

/// `--n44-dev-check SET --n44-dev-visits IDS --n44-dev-configs A,B`: the
/// replay against the network, on the named visits: each configuration run
/// by `run_configs` (one inference per frame, as every scorer runs it) and
/// from the detections files (`replay`) must give the same perceived people,
/// states, confirmed states and alerts on every frame. Refused on the first
/// difference.
pub(super) fn check(lab: &Lab, a: &Args, name: &str) -> Result<(), String> {
    let [model] = &a.models[..] else { return Err("--n44-dev-check --models M: one model".into()) };
    if a.n44_dev_visits.is_none() {
        return Err("--n44-dev-check needs --n44-dev-visits".into());
    }
    let h = part_e::stature(a)?;
    let names = a.n44_dev_configs.clone().ok_or("--n44-dev-check needs --n44-dev-configs")?;
    let configs: Vec<PerceptionConfig> = names.iter().map(|n| dev_config(n, h)).collect::<Result<_, _>>()?;
    let replayed = replay(lab, a, name, &configs, &[], model)?;
    let mut checked = 0usize;
    for r in &replayed {
        let file = std::fs::File::open(r.cond.dir.join("frames.u8")).map_err(|e| e.to_string())?;
        let (all_offsets, _) = offsets_of(&r.cond.episodes);
        let episodes: Vec<Episode> = r.ks.iter().map(|&k| r.cond.episodes[k].clone()).collect();
        let (offsets, total) = offsets_of(&episodes);
        let mut frames = vec![0u8; total * PX];
        for (j, &k) in r.ks.iter().enumerate() {
            let n = episodes[j].frames.len();
            file.read_exact_at(&mut frames[offsets[j] * PX..(offsets[j] + n) * PX], (all_offsets[k] * PX) as u64).map_err(|e| e.to_string())?;
        }
        let set = EpisodeSet { episodes, frames, offsets };
        let direct = run_configs(lab, model, &set, &configs)?;
        for (c, (x, y)) in direct.iter().zip(&r.runs).enumerate() {
            for (j, (ex, ey)) in x.episodes.iter().zip(&y.episodes).enumerate() {
                let id = &set.episodes[j].id;
                let same_people = ex.people == ey.people;
                let same_alerts = ex.alerts.iter().map(|(i, al)| (*i, al.kind)).eq(ey.alerts.iter().map(|(i, al)| (*i, al.kind)));
                if !(same_people && ex.states == ey.states && ex.confirmed == ey.confirmed && same_alerts) {
                    return Err(format!("{id} under {}: the replay differs from the network's run (people {same_people}, alerts {same_alerts})", names[c]));
                }
                checked += ex.states.len();
            }
        }
    }
    println!("n44-dev check: {checked} frames × configuration identical between the network's run and the replay ({})", names.join(", "));
    Ok(())
}

/// `--n44-dev-e2-page --part-e2 --n44-dev-configs A,B,..`: Part E's own page
/// code (`part_e::page`, E.4's bars (a)-(f)) on E2-A to E2-E replayed, each
/// named configuration as P1 against P0, under the one model of `--models`
/// (M1). Part E's page scores two models; the replayed model fills both of
/// its slots, and only its M1 lines are read. Development data (E2's sets,
/// scored once at e1615a2b); it decides nothing.
pub(super) fn e2_page(lab: &Lab, a: &Args) -> Result<(), String> {
    let [model] = &a.models[..] else { return Err("--n44-dev-e2-page --models M1: one model".into()) };
    let h = part_e::stature(a)?;
    let names = a.n44_dev_configs.clone().ok_or("--n44-dev-e2-page needs --n44-dev-configs")?;
    let mut configs = vec![PerceptionConfig::p0()];
    for n in &names {
        configs.push(dev_config(n, h)?);
    }
    let sha = file_sha256(model);
    let mut sets: Vec<Vec<part_e::ERun>> = Vec::new();
    for (set, name) in Set::VALIDATION.iter().zip(["E2-A", "E2-B", "E2-C", "E2-D", "E2-E"]) {
        let mut runs = Vec::new();
        for r in replay(lab, a, name, &configs, &[], model)? {
            let cond = r.cond.econd.ok_or(format!("{name}: not a Part E condition"))?;
            if cond.set != *set || r.ks.len() != r.cond.episodes.len() {
                return Err(format!("{name} {}: every visit of Part E's {} is needed", r.cond.condition, set.name()));
            }
            let (_, frames) = offsets_of(&r.cond.episodes);
            let check = CacheCheck { episodes: Vec::new(), frames: 0, first_difference: None };
            runs.push(part_e::ERun { cond, episodes: r.cond.episodes.clone(), cells: Vec::new(), frames, sha256: r.cond.pin.sha256.clone(), scripts_sha256: r.cond.pin.scripts_sha256.clone(), rendered_at: "7aee1e6f (Part E2's render)".into(), check, });
            let last = runs.last_mut().expect("pushed");
            last.cells = vec![r.runs.clone(), r.runs];
        }
        sets.push(runs);
    }
    let camera = lab.camera(0, Default::default())?.calibration().position;
    let camera = [camera[0] as f32, camera[1] as f32];
    let mut md = format!("# N-44 development: Part E's bars (a)-(f) on E2's sets, replayed\n\nDevelopment data; decides nothing. Model {} ({sha}) in both of the page's slots: only its M1 lines are read. Each configuration as P1 against P0 (`part_e::page`, unchanged).\n\n", model.display());
    let mut body = serde_json::Map::new();
    for (k, n) in names.iter().enumerate() {
        let as_p1: Vec<Vec<part_e::ERun>> = sets.iter().map(|runs| runs.iter().map(|r| part_e::ERun { cells: r.cells.iter().map(|m| vec![m[0].clone(), m[k + 1].clone()]).collect(), ..r.clone() }).collect()).collect();
        let (_, page) = part_e::page(a, &as_p1, &[model.clone(), model.clone()], &[sha.clone(), sha.clone()], h, camera)?;
        let bars: Vec<&serde_json::Value> = page["bars"].as_array().map(|v| v.iter().filter(|b| b["model"] == "M1").collect()).unwrap_or_default();
        let fails: Vec<String> = bars.iter().filter(|b| b["pass"] == false).map(|b| format!("({}) {}", b["group"].as_str().unwrap_or(""), b["measure"].as_str().unwrap_or(""))).collect();
        let _ = writeln!(md, "## {n} as P1\n\n{} of {} M1 bars pass.{}\n", bars.len() - fails.len(), bars.len(), if fails.is_empty() { String::new() } else { format!(" Failing:\n\n- {}", fails.join("\n- ")) });
        for b in &bars {
            let _ = writeln!(md, "- ({}) {} {}: {}", b["group"].as_str().unwrap_or(""), b["post"].as_str().unwrap_or(""), b["measure"].as_str().unwrap_or(""), if b["pass"] == true { "pass" } else { "FAIL" });
        }
        let _ = writeln!(md);
        body.insert(n.clone(), serde_json::json!({ "bars": bars, "measures": page["measures"] }));
    }
    write_page(a, &md, &serde_json::Value::Object(body))
}

/// One track's birth, as `births` lists it.
#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Birth {
    pub(super) visit: String,
    pub(super) frame: usize,
    /// s after the true entry and after the true exit.
    pub(super) after_entry_s: f32,
    pub(super) after_exit_s: f32,
    /// The perceiver's state on the frame before.
    pub(super) state: String,
    pub(super) track: u32,
    pub(super) first: Option<[f32; 2]>,
    pub(super) door_m: Option<f32>,
    /// The nearest other track (reported or not) on the birth frame: its
    /// distance from the new track's first position (m), its age (s), its
    /// first position's distance to the door zone, and how far it moved over
    /// the second before (m).
    pub(super) other_m: Option<f32>,
    pub(super) other_age_s: Option<f32>,
    pub(super) other_first_door_m: Option<f32>,
    pub(super) other_moved_m: Option<f32>,
    /// Who it is: the nearest true person to its first position and how far.
    pub(super) truth: String,
    pub(super) truth_m: f32,
    /// Whether it took the resident's identity within 2 s of its birth.
    pub(super) took: bool,
    /// Frames it was confirmed for in its first 2 s.
    pub(super) seen_frames: usize,
}

/// Every track born from 5 s before the true entry to 10 s after the true
/// exit of one visit replayed under `cfg`.
fn births(lab: &Lab, scene: &EpisodeScene, e: &Episode, frames: &[CachedFrame], fits: Option<&[detections::FrameFits]>, cfg: PerceptionConfig, v: usize) -> Result<Vec<Birth>, String> {
    let room = &scene.room;
    let mut p = scene.perceivers(lab, e, &[cfg]).pop().expect("one");
    let truth_r: Vec<Option<PersonState>> = e.frames.iter().map(|f| f.people.iter().find(|q| q.role == vigil_core::state::Role::Resident).map(|q| q.truth_state)).collect();
    let entry = truth_r.iter().position(inside).ok_or("no stay")?;
    let exit = (entry..truth_r.len()).find(|&i| !inside(&truth_r[i])).unwrap_or(truth_r.len());
    let t: Vec<f32> = e.frames.iter().map(|f| f.t).collect();
    let mut known = std::collections::BTreeSet::new();
    let mut hist: std::collections::BTreeMap<u32, Vec<(usize, Option<[f32; 2]>)>> = Default::default();
    let mut out: Vec<Birth> = Vec::new();
    let mut resident_by_frame = Vec::new();
    let mut reported: Vec<Vec<u32>> = Vec::new();
    let mut states: Vec<String> = Vec::new();
    for (i, f) in e.frames.iter().enumerate() {
        let (_, pf) = replay_frame(&mut p, frames, fits, v, i, f.t)?;
        states.push(format!("{:?}", pf.resident_state));
        resident_by_frame.push(p.resident_track());
        reported.push(pf.people.iter().map(|q| q.track_id).collect());
        for tr in p.tracks() {
            hist.entry(tr.id).or_default().push((i, tr.position));
        }
        let window = i + 25 >= entry && i <= exit + 50;
        for tr in p.tracks() {
            if !known.insert(tr.id) || !window {
                continue;
            }
            let first = tr.first_position;
            let others: Vec<&vigil_perception::track::Track> = p.tracks().iter().filter(|o| o.id != tr.id).collect();
            let near = first.and_then(|q| others.iter().filter_map(|o| o.position.map(|op| ((op[0] - q[0]).hypot(op[1] - q[1]), *o))).min_by(|a, b| a.0.total_cmp(&b.0)));
            let moved = near.and_then(|(_, o)| {
                let h = hist.get(&o.id)?;
                let now = h.last()?.1?;
                let then = h.iter().rev().find(|(k, _)| *k + 5 <= i)?.1?;
                Some((now[0] - then[0]).hypot(now[1] - then[1]))
            });
            let (who, dist) = first.map_or(("unplaced".to_string(), f32::INFINITY), |q| {
                f.people
                    .iter()
                    .map(|x| (format!("{}{}", x.id, if x.role == vigil_core::state::Role::Resident { "(R)" } else { "" }), (x.position[0] - q[0]).hypot(x.position[1] - q[1])))
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .unwrap_or(("nobody".into(), f32::INFINITY))
            });
            out.push(Birth {
                visit: e.id.clone(),
                frame: i,
                after_entry_s: t[i] - t[entry],
                after_exit_s: t[i] - t[exit.min(t.len() - 1)],
                state: String::new(),
                track: tr.id,
                first,
                door_m: first.map(|q| room.dist_to_bathroom_door(q)),
                other_m: near.map(|(m, _)| m),
                other_age_s: near.map(|(_, o)| f.t - o.first_t),
                other_first_door_m: near.and_then(|(_, o)| o.first_position.map(|q| room.dist_to_bathroom_door(q))),
                other_moved_m: moved,
                truth: who,
                truth_m: dist,
                took: false,
                seen_frames: 0,
            });
        }
    }
    // The state before each birth, whether it took the identity, and for how long it was reported.
    for b in &mut out {
        b.state = if b.frame > 0 { states[b.frame - 1].clone() } else { String::new() };
        let end = (b.frame + 10).min(e.frames.len());
        b.took = (b.frame..end).any(|i| resident_by_frame[i] == Some(b.track));
        b.seen_frames = (b.frame..end).filter(|&i| reported[i].contains(&b.track)).count();
    }
    Ok(out)
}

/// `--n44-dev-births SET --n44-dev-configs C`: every track born around each
/// stay (`births`) under configuration C, as JSON lines on the page's JSON
/// and a table on its page.
/// One reported track's step between two consecutive frames it was reported
/// on (N-49's development): the floor step, whether both postures were
/// upright, and whether the true person paired with it (`door_leaf::frame_pairs`)
/// was the same on both frames.
#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Step {
    pub(super) visit: String,
    pub(super) frame: usize,
    pub(super) track: u32,
    pub(super) step_m: f32,
    pub(super) frames: usize,
    pub(super) upright: bool,
    /// "same", "other" (a different true person: the tracker switched), or "unpaired".
    pub(super) pairing: String,
    pub(super) resident: bool,
}

/// Every step of every reported track of one visit replayed under `cfg`.
fn steps(lab: &Lab, scene: &EpisodeScene, e: &Episode, frames: &[CachedFrame], fits: Option<&[detections::FrameFits]>, cfg: PerceptionConfig, v: usize) -> Result<Vec<Step>, String> {
    let mut p = scene.perceivers(lab, e, &[cfg]).pop().expect("one");
    let upright = |q: PerceivedPosture| matches!(q, PerceivedPosture::Standing | PerceivedPosture::Walking);
    // track -> (frame, position, upright, paired true person)
    let mut last: std::collections::BTreeMap<u32, (usize, [f32; 2], bool, Option<String>)> = Default::default();
    let mut out = Vec::new();
    for (i, f) in e.frames.iter().enumerate() {
        let (_, pf) = replay_frame(&mut p, frames, fits, v, i, f.t)?;
        let truth: Vec<[f32; 2]> = f.people.iter().map(|q| q.position).collect();
        let at: Vec<Option<[f32; 2]>> = pf.people.iter().map(|q| q.position).collect();
        let pairs = door_leaf::frame_pairs(&truth, &at);
        for (j, q) in pf.people.iter().enumerate() {
            let Some(pos) = q.position else { continue };
            let who = pairs.iter().find(|(_, pj)| *pj == j).map(|(ti, _)| f.people[*ti].id.clone());
            if let Some((k, prev, up, was)) = last.get(&q.track_id) {
                let pairing = match (was, &who) {
                    (Some(a), Some(b)) if a == b => "same",
                    (Some(_), Some(_)) => "other",
                    _ => "unpaired",
                };
                out.push(Step {
                    visit: e.id.clone(),
                    frame: i,
                    track: q.track_id,
                    step_m: (pos[0] - prev[0]).hypot(pos[1] - prev[1]),
                    frames: i - k,
                    upright: *up && upright(q.posture),
                    pairing: pairing.into(),
                    resident: q.role == vigil_core::state::Role::Resident,
                });
            }
            last.insert(q.track_id, (i, pos, upright(q.posture), who));
        }
    }
    Ok(out)
}

/// `--n44-dev-steps SET --n44-dev-configs C` (N-49's development): every
/// reported track's frame-to-frame floor step, by whether both postures were
/// upright and whether the tracker kept the same true person; the steps'
/// quantiles per class, and every switch step by name.
pub(super) fn steps_report(lab: &Lab, a: &Args, name: &str) -> Result<(), String> {
    let [model] = &a.models[..] else { return Err("--n44-dev-steps --models M: one model".into()) };
    let h = part_e::stature(a)?;
    let names = a.n44_dev_configs.clone().ok_or("--n44-dev-steps needs --n44-dev-configs C")?;
    let [cname] = &names[..] else { return Err("--n44-dev-steps: one configuration".into()) };
    let cfg = dev_config(cname, h)?;
    let v = variant_of(&cfg, h)?;
    let held = Held::of_config(a, &cfg)?;
    let model_sha = file_sha256(model);
    let scene = EpisodeScene::new(lab, model)?;
    let mut all: Vec<Step> = Vec::new();
    for c in dev_conds(lab, a, name)? {
        let ks = picked(a, &c)?;
        let per: Vec<Vec<Step>> = ks
            .par_iter()
            .map(|&k| {
                let (frames, sha) = read_visit_sha(&c, &held, k, &model_sha)?;
                let fits = read_fits(&c, &held, k, &sha, frames.len());
                steps(lab, &scene, &c.episodes[k], &frames, fits.as_deref(), cfg, v)
            })
            .collect::<Result<_, String>>()?;
        all.extend(per.into_iter().flatten());
    }
    let q = |mut v: Vec<f32>, p: f32| -> f32 {
        if v.is_empty() {
            return f32::NAN;
        }
        v.sort_by(f32::total_cmp);
        v[((v.len() - 1) as f32 * p).round() as usize]
    };
    let mut md = format!("# N-49 development: reported tracks' frame-to-frame floor steps, {name}, {cname}\n\nConsecutive frames only (one frame apart). Classes by the true person `door_leaf::frame_pairs` pairs with the track on both frames.\n\n| class | steps | median m | p95 m | p99 m | p99.9 m | max m | over 0.8 m | over 1.0 m | over 1.2 m |\n|---|---|---|---|---|---|---|---|---|---|\n");
    let one: Vec<&Step> = all.iter().filter(|s| s.frames == 1).collect();
    for (label, pick) in [
        ("same person, upright to upright", Box::new(|s: &&Step| s.pairing == "same" && s.upright) as Box<dyn Fn(&&Step) -> bool>),
        ("same person, a posture not upright", Box::new(|s: &&Step| s.pairing == "same" && !s.upright)),
        ("another person (a switch), upright to upright", Box::new(|s: &&Step| s.pairing == "other" && s.upright)),
        ("another person (a switch), not upright", Box::new(|s: &&Step| s.pairing == "other" && !s.upright)),
        ("unpaired on either frame", Box::new(|s: &&Step| s.pairing == "unpaired")),
    ] {
        let v: Vec<f32> = one.iter().filter(|s| pick(s)).map(|s| s.step_m).collect();
        let over = |m: f32| v.iter().filter(|x| **x > m).count();
        let _ = writeln!(md, "| {label} | {} | {:.3} | {:.3} | {:.3} | {:.3} | {:.3} | {} | {} | {} |", v.len(), q(v.clone(), 0.5), q(v.clone(), 0.95), q(v.clone(), 0.99), q(v.clone(), 0.999), q(v.clone(), 1.0), over(0.8), over(1.0), over(1.2));
    }
    let _ = writeln!(md, "\nSwitch steps (another person), one frame apart:\n");
    for s in one.iter().filter(|s| s.pairing == "other") {
        let _ = writeln!(md, "- {} frame {} track #{}{} step {:.2} m{}", s.visit, s.frame, s.track, if s.resident { " (taken for the resident)" } else { "" }, s.step_m, if s.upright { ", upright" } else { "" });
    }
    let _ = writeln!(md, "\nSame-person upright steps over 0.8 m:\n");
    for s in one.iter().filter(|s| s.pairing == "same" && s.upright && s.step_m > 0.8) {
        let _ = writeln!(md, "- {} frame {} track #{} step {:.2} m", s.visit, s.frame, s.track, s.step_m);
    }
    write_page(a, &md, &serde_json::json!({ "development": "N-49 tracker steps; scores nothing", "set": name, "config": cname, "steps": all.len() }))
}

/// Two people placed within this of each other count as placed together
/// (`collisions_report`), m [D: two people standing side by side are about
/// a shoulder width apart, 0.4 m or more between their centres].
const TOGETHER_M: f32 = 0.3;
/// Placed together while no two true people (outside the bathroom) are
/// within this of each other: the placement, not the people, together, m [D].
const APART_M: f32 = 0.5;

/// No two of the frame's true people outside the bathroom within `APART_M`.
fn true_apart(f: &vigil_contract::WorldFrame) -> bool {
    let seen: Vec<[f32; 2]> = f.people.iter().filter(|q| q.truth_state != PersonState::InBathroom).map(|q| q.position).collect();
    (0..seen.len()).all(|x| (x + 1..seen.len()).all(|y| (seen[x][0] - seen[y][0]).hypot(seen[x][1] - seen[y][1]) > APART_M))
}

/// `--n44-dev-collisions SET [--n44-dev-configs C]` (N-49's development):
/// from the detections alone, under C's placement and decoding (the cell by
/// default; `cell+k` exclusive keypoint peaks), the frames on which two
/// people are placed at the same floor point (within 1 mm), and how: both by
/// a joint, with the same keypoint (the decoder gave both the same peak), or
/// otherwise; the frames with two placed within `TOGETHER_M`, and with a
/// keypoint the same for two people. Under another decoding than the
/// shipped one, each condition's comparison with it (`Compared`, summed).
pub(super) fn collisions_report(lab: &Lab, a: &Args, name: &str) -> Result<(), String> {
    let [model] = &a.models[..] else { return Err("--n44-dev-collisions --models M: one model".into()) };
    let h = part_e::stature(a)?;
    let cname = match a.n44_dev_configs.as_deref() {
        None => "cell".to_string(),
        Some([one]) => one.clone(),
        Some(_) => return Err("--n44-dev-collisions: one configuration".into()),
    };
    let cfg = dev_config(&cname, h)?;
    let v = variant_of(&cfg, h)?;
    let held = Held::of_config(a, &cfg)?;
    let other_decoding = cfg.decode != DecodeConfig::default();
    let model_sha = file_sha256(model);
    let mut md = format!("# N-49 development: two people placed at one floor point, {name}, {cname}\n\n| condition | frames | frames with two people or more | with two at one point | same joint, same keypoint | other | with two within {TOGETHER_M} m | of which no two true people within {APART_M} m | with a keypoint the same for two |\n|---|---|---|---|---|---|---|---|---|\n");
    let mut cmp_md = String::new();
    let mut examples = Vec::new();
    let mut shared_examples = Vec::new();
    let mut together_examples = Vec::new();
    let mut total = Compared::default();
    for c in dev_conds(lab, a, name)? {
        let ks = picked(a, &c)?;
        let (mut frames_n, mut multi, mut coll, mut same_kp, mut other, mut together, mut together_apart, mut shared) = (0usize, 0usize, 0usize, 0usize, 0usize, 0usize, 0usize, 0usize);
        let mut sum = Compared::default();
        for &k in &ks {
            let (frames, sha) = read_visit_sha(&c, &held, k, &model_sha)?;
            let shipped_frames = if other_decoding {
                sum.add(&read_cmp(&c, &held, k, &sha).ok_or(format!("{}: no comparison beside its detections", c.episodes[k].id))?);
                Some(read_visit(&c, &Held::of(a, DecodeConfig::default())?, k, &model_sha)?)
            } else {
                None
            };
            for (i, f) in frames.iter().enumerate() {
                frames_n += 1;
                let Some(d) = f.detections(v) else { continue };
                if d.decoded.people.len() < 2 {
                    continue;
                }
                multi += 1;
                let ps = &d.decoded.people;
                let shares = (0..ps.len()).any(|x| (x + 1..ps.len()).any(|y| ps[x].keypoints.iter().zip(&ps[y].keypoints).any(|(s, t)| s[0] == t[0] && s[1] == t[1])));
                shared += usize::from(shares);
                if let (true, Some(sf)) = (shares && shared_examples.len() < 20, &shipped_frames) {
                    // Which keypoint, where each holds it, and where the shipped decoding had it.
                    let mut what = Vec::new();
                    for x in 0..ps.len() {
                        for y in x + 1..ps.len() {
                            for (kk, (s, t)) in ps[x].keypoints.iter().zip(&ps[y].keypoints).enumerate() {
                                if s[0] == t[0] && s[1] == t[1] {
                                    let was = |z: usize| sf[i].decoded.people.get(z).map(|q| [q.keypoints[kk][0], q.keypoints[kk][1]]);
                                    what.push(format!("keypoint {kk} of people {x} and {y} at [{}, {}] (shipped {:?} / {:?}; boxes {:?} / {:?})", s[0], s[1], was(x), was(y), ps[x].region.bbox_px, ps[y].region.bbox_px));
                                }
                            }
                        }
                    }
                    shared_examples.push(format!("{} frame {i} of {} people: {}", c.episodes[k].id, ps.len(), what.join("; ")));
                }
                let mut hit = None;
                let mut near = false;
                for x in 0..d.positions.len() {
                    for y in x + 1..d.positions.len() {
                        if let (Some(p), Some(q)) = (d.positions[x], d.positions[y]) {
                            let m = (p[0] - q[0]).hypot(p[1] - q[1]);
                            if m <= TOGETHER_M && !near && together_examples.len() < 30 {
                                // The joint's cell (its refined keypoint's), and which of the frame's people regions hold it.
                                let holders = |v: &[f32; 3]| -> String {
                                    use vigil_perception::spec::{GRID_W, PAD_TOP, STRIDE};
                                    let (cx, cy) = ((v[0] / STRIDE as f32).floor() as usize, ((v[1] + PAD_TOP as f32) / STRIDE as f32).floor() as usize);
                                    let held: Vec<String> = ps.iter().enumerate().filter(|(_, q)| q.region.cells.contains(&(cy * GRID_W + cx))).map(|(w, _)| w.to_string()).collect();
                                    format!("cell ({cx}, {cy}) held by [{}]", held.join(", "))
                                };
                                let kp = |z: usize| match d.placed[z] {
                                    vigil_perception::PlacedBy::Joint(j) => {
                                        let v = d.decoded.people[z].keypoints.get(j);
                                        format!("person {z} box {:?} centroid {:?}: joint {j} {:?} {}", ps[z].region.bbox_px, ps[z].region.centroid_px, v.map(|v| [v[0].round(), v[1].round(), (v[2] * 100.0).round() / 100.0]), v.map_or(String::new(), holders))
                                    }
                                    o => format!("person {z} box {:?}: {o:?}", ps[z].region.bbox_px),
                                };
                                together_examples.push(format!("{} frame {i}: {m:.2} m apart, {} / {}", c.episodes[k].id, kp(x), kp(y)));
                            }
                            near |= m <= TOGETHER_M;
                            if (p[0] - q[0]).hypot(p[1] - q[1]) <= 1e-3 {
                                let kp = match (d.placed[x], d.placed[y]) {
                                    (vigil_perception::PlacedBy::Joint(j), vigil_perception::PlacedBy::Joint(l)) if j == l => {
                                        let (a1, b1) = (d.decoded.people[x].keypoints.get(j), d.decoded.people[y].keypoints.get(j));
                                        a1.zip(b1).is_some_and(|(s, t)| s[0] == t[0] && s[1] == t[1])
                                    }
                                    _ => false,
                                };
                                hit = Some(kp);
                            }
                        }
                    }
                }
                match hit {
                    Some(true) => {
                        coll += 1;
                        same_kp += 1;
                        if examples.len() < 40 {
                            examples.push(format!("{} frame {i}", c.episodes[k].id));
                        }
                    }
                    Some(false) => {
                        coll += 1;
                        other += 1;
                    }
                    None => {}
                }
                together += usize::from(near);
                together_apart += usize::from(near && true_apart(&c.episodes[k].frames[i]));
            }
        }
        let _ = writeln!(md, "| {} {} | {frames_n} | {multi} | {coll} | {same_kp} | {other} | {together} | {together_apart} | {shared} |", c.set, c.condition);
        if other_decoding {
            let [n0, n1, n2] = sum.by_people;
            let [i0, i1, i2] = sum.identical;
            let _ = writeln!(cmp_md, "| {} {} | {} | {i0} of {n0} | {i1} of {n1} | {i2} of {n2} | {} of {} | {} |", c.set, c.condition, sum.frames_run, sum.as_cached, sum.frames_run, sum.copied_empty);
            total.add(&sum);
        }
    }
    if other_decoding {
        let [n0, n1, n2] = total.by_people;
        let [i0, i1, i2] = total.identical;
        let _ = writeln!(md, "\n## Against the shipped decoding, frame by frame\n\nEach frame the network ran on, decoded both ways from the same outputs, by its people under the shipped decoding; identical: the frame's encoded bytes (the decoded outputs and both placements' positions) the same. Next column: this build's shipped decoding byte-identical to the shipped cache's frame (made before the decoder changed). Last: frames the shipped cache found no one on, taken from it unrun (`--n44-dev-occupied`).\n\n| condition | frames run | no one: identical | one person: identical | two or more: identical | shipped decoding as cached | no one, not run |\n|---|---|---|---|---|---|---|\n{cmp_md}| all | {} | {i0} of {n0} | {i1} of {n1} | {i2} of {n2} | {} of {} | {} |", total.frames_run, total.as_cached, total.frames_run, total.copied_empty);
    }
    let _ = writeln!(md, "\nFirst frames with the same keypoint: {}\n", examples.join(", "));
    if other_decoding {
        let _ = writeln!(md, "First frames with a keypoint the same for two:\n");
        for x in &shared_examples {
            let _ = writeln!(md, "- {x}");
        }
        let _ = writeln!(md);
    }
    let _ = writeln!(md, "First frames with two placed within {TOGETHER_M} m (how each was placed; a joint's keypoint u, v px and confidence):\n");
    for x in &together_examples {
        let _ = writeln!(md, "- {x}");
    }
    write_page(a, &md, &serde_json::json!({ "development": "N-49 placement collisions; scores nothing", "set": name, "config": cname, "compared": other_decoding.then_some(&total) }))
}

/// `--n44-dev-placements SET [--n44-dev-configs C]` (N-64's development):
/// from the detections alone, under C's placement and decoding (the cell by
/// default), every person placed by a joint (`PlacedBy::Joint`), against
/// where their region's centre lies on the torso plane
/// (`Perceiver::centroid_on_torso_plane`, the placement check's reference):
/// the distance between the two, on frames with one person and with two or
/// more; and each placement's distance to the nearest true person outside
/// the bathroom, the joint's and the centre's, where they lie more than a
/// metre apart.
pub(super) fn placements_report(lab: &Lab, a: &Args, name: &str) -> Result<(), String> {
    let [model] = &a.models[..] else { return Err("--n44-dev-placements --models M: one model".into()) };
    let h = part_e::stature(a)?;
    let cname = match a.n44_dev_configs.as_deref() {
        None => "cell".to_string(),
        Some([one]) => one.clone(),
        Some(_) => return Err("--n44-dev-placements: one configuration".into()),
    };
    let cfg = dev_config(&cname, h)?;
    let v = variant_of(&cfg, h)?;
    let held = Held::of_config(a, &cfg)?;
    let model_sha = file_sha256(model);
    let scene = EpisodeScene::new(lab, model)?;
    const LIMITS: [f32; 6] = [0.6, 0.8, 1.0, 1.2, 1.5, 2.0];
    let mut md = format!("# N-64 development: joint placements against their region's centre on the torso plane, {name}, {cname}\n\nEach person placed by a joint, on frames with one person and with two or more: the distance from the joint's placement to the region's centre on the posture's torso plane (the placement check's reference).\n\n| condition | people | joint placements, one person / two or more | p50 | p90 | p99 | p99.9 | max | over {} m |\n|---|---|---|---|---|---|---|---|---|\n", LIMITS.map(|l| format!("{l}")).join(" / "));
    let mut far_md = String::new();
    let mut skel_md = String::new();
    let mut moved_md = String::new();
    let mut sens_md = String::new();
    let mut body = Vec::new();
    // The skeleton check as the replay runs it (`+p`, `Perceiver::check_placements`).
    let pcfg = PerceptionConfig { joint_check_m: DEV_JOINT_CHECK_M, ..cfg };
    // One moved placement: people on the frame, the nearest true person before and after, visit, frame, how placed before and after.
    type Moved = (usize, Option<f32>, Option<f32>, String, usize, String, String);
    for c in dev_conds(lab, a, name)? {
        let ks = picked(a, &c)?;
        // (distance, people on the frame, the joint's and the centre's distance to the nearest true person, visit, frame)
        #[allow(clippy::type_complexity)]
        let per: Vec<(Vec<(f32, usize, Option<f32>, Option<f32>, String, usize)>, Vec<(f32, usize)>, Vec<Moved>, [usize; 3])> = ks
            .par_iter()
            .map(|&k| {
                let e = &c.episodes[k];
                let (frames, _) = read_visit_sha(&c, &held, k, &model_sha)?;
                let mut ps = scene.perceivers(lab, e, &[cfg, pcfg]);
                let (pc, p) = (ps.pop().ok_or("no perceiver")?, ps.pop().ok_or("no perceiver")?);
                // The sensitivity: frames the check changes at each of SENSITIVITY_M.
                let sens = scene.perceivers(lab, e, &SENSITIVITY_M.map(|x| PerceptionConfig { joint_check_m: x, ..cfg }));
                let mut changed = [0usize; 3];
                let (mut out, mut skel, mut moved) = (Vec::new(), Vec::new(), Vec::new());
                for (i, f) in frames.iter().enumerate() {
                    let Some(d) = f.detections(v) else { continue };
                    let truth: Vec<[f32; 2]> = e.frames[i].people.iter().filter(|q| q.truth_state != PersonState::InBathroom).map(|q| q.position).collect();
                    let nearest = |x: [f32; 2]| truth.iter().map(|t| (t[0] - x[0]).hypot(t[1] - x[1])).min_by(f32::total_cmp);
                    let n = d.decoded.people.len();
                    for ((q, pos), by) in d.decoded.people.iter().zip(&d.positions).zip(&d.placed) {
                        let (vigil_perception::PlacedBy::Joint(_), Some(jp)) = (by, pos) else { continue };
                        if let Some(cp) = p.centroid_on_torso_plane(q) {
                            out.push(((jp[0] - cp[0]).hypot(jp[1] - cp[1]), n, nearest(*jp), nearest(cp), e.id.clone(), i));
                        }
                        let pts = pc.joint_floor_points(q);
                        if pts.len() >= 3 {
                            let med = |j: usize| {
                                let mut s: Vec<f32> = pts.iter().map(|(_, x)| x[j]).collect();
                                s.sort_by(f32::total_cmp);
                                s[s.len() / 2]
                            };
                            skel.push(((jp[0] - med(0)).hypot(jp[1] - med(1)), n));
                        }
                    }
                    let mut d2 = d.clone();
                    pc.check_placements(&mut d2);
                    for z in 0..n {
                        if d2.positions[z] != d.positions[z] {
                            moved.push((n, d.positions[z].and_then(nearest), d2.positions[z].and_then(nearest), e.id.clone(), i, format!("{:?}", d.placed[z]), format!("{:?}", d2.placed[z])));
                        }
                    }
                    for (j, s) in sens.iter().enumerate() {
                        let mut d3 = d.clone();
                        s.check_placements(&mut d3);
                        changed[j] += usize::from(d3 != d);
                    }
                }
                Ok((out, skel, moved, changed))
            })
            .collect::<Result<_, String>>()?;
        let mut rows = Vec::new();
        let mut skel = Vec::new();
        let mut moved: Vec<Moved> = Vec::new();
        let mut changed = [0usize; 3];
        for (r, s, m, ch) in per {
            rows.extend(r);
            skel.extend(s);
            moved.extend(m);
            for j in 0..3 {
                changed[j] += ch[j];
            }
        }
        let _ = writeln!(sens_md, "| {} {} | {} | {} | {} |", c.set, c.condition, changed[0], changed[1], changed[2]);
        for (label, pick) in [("one person", 1usize), ("two or more", 2usize)] {
            let ds: Vec<f32> = skel.iter().filter(|r| r.1.min(2) == pick).map(|r| r.0).collect();
            let over: Vec<String> = LIMITS.iter().map(|l| ds.iter().filter(|x| **x > *l).count().to_string()).collect();
            let q = |x: f32| if ds.is_empty() { "-".to_string() } else { format!("{:.2}", percentile(&ds, x)) };
            let _ = writeln!(skel_md, "| {} {} | {label} | {} | {} | {} | {} | {} | {} | {} |", c.set, c.condition, ds.len(), q(0.5), q(0.9), q(0.99), q(0.999), q(1.0), over.join(" / "));
        }
        let nearer = moved.iter().filter(|m| matches!((m.1, m.2), (Some(b), Some(x)) if x < b)).count();
        let med = |v: Vec<f32>| if v.is_empty() { "-".to_string() } else { format!("{:.2}", percentile(&v, 0.5)) };
        let _ = writeln!(moved_md, "| {} {} | {} | {} | {nearer} | {} | {} |", c.set, c.condition, moved.len(), moved.iter().filter(|m| m.0 == 1).count(), med(moved.iter().filter_map(|m| m.1).collect()), med(moved.iter().filter_map(|m| m.2).collect()));
        let show = if a.n44_dev_visits.is_some() { moved.len() } else { 15 };
        for m in moved.iter().take(show) {
            let _ = writeln!(moved_md, "|  | {} frame {} ({} people): {} → {}; nearest truth {} → {} |  |  |  |  |", m.3, m.4, m.0, m.5, m.6, m.1.map_or("-".into(), |x| format!("{x:.2} m")), m.2.map_or("-".into(), |x| format!("{x:.2} m")));
        }
        body.push(serde_json::json!({ "set": c.set, "condition": c.condition, "moved": moved.len(), "movedNearer": nearer }));
        for (label, pick) in [("one person", 1usize), ("two or more", 2usize)] {
            let ds: Vec<f32> = rows.iter().filter(|r| r.1.min(2) == pick).map(|r| r.0).collect();
            let over: Vec<String> = LIMITS.iter().map(|l| ds.iter().filter(|x| **x > *l).count().to_string()).collect();
            let q = |x: f32| if ds.is_empty() { "-".to_string() } else { format!("{:.2}", percentile(&ds, x)) };
            let _ = writeln!(md, "| {} {} | {label} | {} | {} | {} | {} | {} | {} | {} |", c.set, c.condition, ds.len(), q(0.5), q(0.9), q(0.99), q(0.999), q(1.0), over.join(" / "));
            body.push(serde_json::json!({ "set": c.set, "condition": c.condition, "people": label, "n": ds.len(), "over": over }));
        }
        // Where the two lie more than DEV_JOINT_CHECK_M apart: which is nearer a true person.
        let far: Vec<_> = rows.iter().filter(|r| r.0 > DEV_JOINT_CHECK_M).collect();
        let centre_nearer = far.iter().filter(|r| matches!((r.2, r.3), (Some(j), Some(t)) if t < j)).count();
        let joint_err: Vec<f32> = far.iter().filter_map(|r| r.2).collect();
        let centre_err: Vec<f32> = far.iter().filter_map(|r| r.3).collect();
        let med = |v: &[f32]| if v.is_empty() { "-".to_string() } else { format!("{:.2}", percentile(v, 0.5)) };
        let _ = writeln!(far_md, "| {} {} | {} | {} | {} | {} | {} |", c.set, c.condition, far.len(), far.iter().filter(|r| r.1 == 1).count(), centre_nearer, med(&joint_err), med(&centre_err));
        for r in far.iter().take(12) {
            let _ = writeln!(far_md, "|  | {} frame {} ({} people): {:.2} m apart; nearest truth: joint {}, centre {} |  |  |  |  |  |", r.4, r.5, r.1, r.0, r.2.map_or("-".into(), |x| format!("{x:.2} m")), r.3.map_or("-".into(), |x| format!("{x:.2} m")));
        }
    }
    let _ = writeln!(md, "\n## More than {DEV_JOINT_CHECK_M} m apart\n\nWhich placement lies nearer a true person outside the bathroom.\n\n| condition | placements | of them one-person frames | the centre nearer | median distance to the nearest true person, joint | the centre |\n|---|---|---|---|---|---|\n{far_md}");
    let _ = writeln!(md, "\n## The skeleton check (`+p`, {DEV_JOINT_CHECK_M} m)\n\nEach joint placement with three or more sure joints of known height: its distance from those joints' median floor point.\n\n| condition | people | placements | p50 | p90 | p99 | p99.9 | max | over {} m |\n|---|---|---|---|---|---|---|---|---|\n{skel_md}", LIMITS.map(|l| format!("{l}")).join(" / "));
    let _ = writeln!(md, "\n### The placements the check moves\n\n| condition | moved | of them one-person frames | nearer a true person after | median distance to the nearest true person, before | after |\n|---|---|---|---|---|---|\n{moved_md}");
    let _ = writeln!(md, "\n### Sensitivity: frames the check changes\n\n| condition | at {} m | at {} m | at {} m |\n|---|---|---|---|\n{sens_md}", SENSITIVITY_M[0], SENSITIVITY_M[1], SENSITIVITY_M[2]);
    write_page(a, &md, &serde_json::json!({ "development": "N-64 placement check; scores nothing", "set": name, "config": cname, "rows": body }))
}

pub(super) fn births_report(lab: &Lab, a: &Args, name: &str) -> Result<(), String> {
    let [model] = &a.models[..] else { return Err("--n44-dev-births --models M: one model".into()) };
    let h = part_e::stature(a)?;
    let names = a.n44_dev_configs.clone().ok_or("--n44-dev-births needs --n44-dev-configs C")?;
    let [cname] = &names[..] else { return Err("--n44-dev-births: one configuration".into()) };
    let cfg = dev_config(cname, h)?;
    let v = variant_of(&cfg, h)?;
    let held = Held::of_config(a, &cfg)?;
    let model_sha = file_sha256(model);
    let scene = EpisodeScene::new(lab, model)?;
    let mut all = Vec::new();
    for c in dev_conds(lab, a, name)? {
        let ks = picked(a, &c)?;
        let per: Vec<Vec<Birth>> = ks
            .par_iter()
            .map(|&k| {
                let (frames, sha) = read_visit_sha(&c, &held, k, &model_sha)?;
                let fits = read_fits(&c, &held, k, &sha, frames.len());
                births(lab, &scene, &c.episodes[k], &frames, fits.as_deref(), cfg, v)
            })
            .collect::<Result<_, String>>()?;
        all.extend(per.into_iter().flatten());
    }
    let o = |x: Option<f32>| x.map_or("-".into(), |m| format!("{m:.2}"));
    let mut md = format!("# N-44 development: track births, {name}, {cname}\n\n| visit | frame | after entry s | after exit s | state before | track | first | door m | other m | other age s | other first door m | other moved 1 s m | nearest truth | truth m | took | seen of 10 |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|\n");
    for b in &all {
        let _ = writeln!(md, "| {} | {} | {:.1} | {:.1} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {:.2} | {} | {} |", b.visit, b.frame, b.after_entry_s, b.after_exit_s, b.state, b.track, b.first.map_or("-".into(), |q| format!("({:.2},{:.2})", q[0], q[1])), o(b.door_m), o(b.other_m), o(b.other_age_s), o(b.other_first_door_m), o(b.other_moved_m), b.truth, b.truth_m, b.took, b.seen_frames);
    }
    write_page(a, &md, &serde_json::json!({ "development": "track births; scores nothing", "set": name, "config": cname, "births": all }))
}

/// `--n44-dev-replay SET`: the named configurations over the set's
/// detections, each visit judged by the set's measure; the counts, the
/// failing visits, the visits a configuration fails that the first one
/// (the reference) passes, and with `--n44-dev-visits` the frame dumps.
/// One place claim of the companion rule (`Perceiver::place_claims`): the
/// visit, the frame, and whom the born figure is (`c2::claimed`: Some(true)
/// the resident, Some(false) another true person, None no true person).
type Claim = (String, usize, Option<bool>);

/// The companion rule's place claims under configuration `c` (`cfg`, its
/// rule on) over a C2-F condition's replayed visits: each visit run again on
/// its own as `dump` runs it (`replay_frame`), and every birth the rule
/// claims, with whom it is on its first frame among every track seen then.
fn place_claims(lab: &Lab, scene: &EpisodeScene, r: &Replayed, c: usize, cfg: PerceptionConfig) -> Result<Vec<Claim>, String> {
    let (ci, v) = r.var[c];
    let per: Vec<Vec<Claim>> = r
        .ks
        .par_iter()
        .enumerate()
        .map(|(j, &k)| {
            let e = &r.cond.episodes[k];
            let mut p = scene.perceivers(lab, e, &[cfg]).pop().ok_or("no perceiver")?;
            let mut out = Vec::new();
            for (i, f) in e.frames.iter().enumerate() {
                replay_frame(&mut p, &r.frames[ci][j], r.fits[j].as_deref(), v, i, f.t).map_err(|w| format!("{}: frame {i}: {w}", e.id))?;
                let born = p.place_claims(f.t);
                if born.is_empty() {
                    continue;
                }
                let truth: Vec<(String, bool, [f32; 2])> = f.people.iter().map(|q| (q.id.clone(), q.role == vigil_core::state::Role::Resident, q.position)).collect();
                let seen: Vec<(u32, Option<[f32; 2]>)> = p.tracks().iter().filter(|tr| tr.misses == 0).map(|tr| (tr.id, tr.position)).collect();
                out.extend(born.into_iter().map(|b| (e.id.clone(), i, c2::claimed(&truth, &seen, b))));
            }
            Ok(out)
        })
        .collect::<Result<_, String>>()?;
    Ok(per.into_iter().flatten().collect())
}

/// The C2 development plan's P.3 and P.4 on one C2-F condition's replay,
/// below the development replay's own table: per configuration the counts
/// of failing visits and of each class (`c2::Class`) with Wilson 95 %
/// intervals, the returns as Part E4 reports them, the blocked returns, the
/// LongBathroomStay alerts outside the stay and the companion rule's place
/// claims (with the rule on); every failing visit by name with its class and
/// frame, and the claimed births by visit; then P.4's counts and verdict for
/// each candidate (`c1+a1` .. `c1+b4`, against `c1`) and its stopping rule
/// (under `cell` and `c1`). Each configuration is named with its Debug
/// string, and the page with the commit it ran at (the C2 plan's note 1).
fn c2_section(lab: &Lab, scene: &EpisodeScene, r: &Replayed, names: &[String], configs: &[PerceptionConfig]) -> Result<(String, serde_json::Value), String> {
    use vigil_perception_lab::e4;
    let n = r.ks.len();
    let door = |p: [f32; 2]| scene.room.dist_to_bathroom_door(p);
    let judged: Vec<Vec<C2Judged>> = r
        .runs
        .iter()
        .zip(configs)
        .map(|(run, cfg)| run.episodes.iter().enumerate().map(|(j, er)| judge_c2(&r.cond.episodes[r.ks[j]], er, &door, cfg.state.bathroom_door_m)).collect::<Result<Vec<_>, _>>())
        .collect::<Result<_, _>>()?;
    let claims: Vec<Option<Vec<Claim>>> = configs.iter().enumerate().map(|(c, cfg)| if cfg.identity.companion.on() { place_claims(lab, scene, r, c, *cfg).map(Some) } else { Ok(None) }).collect::<Result<_, _>>()?;
    let wil = |k: usize| {
        let (lo, hi) = leaf_retrain::wilson(k, n);
        format!("{k} ({lo:.3}-{hi:.3})")
    };
    let id = |j: usize| r.cond.episodes[r.ks[j]].id.clone();
    let classes = |c: usize| -> Vec<c2::Class> { judged[c].iter().filter_map(|x| x.class.map(|y| y.0)).collect() };
    let count = |c: usize, f: &dyn Fn(c2::Class) -> bool| classes(c).into_iter().filter(|x| f(*x)).count();
    let rets = |c: usize| -> Vec<e4::Return> { judged[c].iter().map(|x| x.ret).collect() };
    let full = super::git(&["rev-parse", "HEAD"]).unwrap_or_else(|| "unknown".into());
    let (_, dirty) = super::checkout();
    let mut md = format!(
        "## The C2 development plan's P.3 and P.4: {} {} ({n} visits)\n\nReplayed at commit {full}{}. Counts of {n} visits, each with its Wilson 95 % interval. Every failing visit classed by `e2::classify_shipped`; Other (b) by its sub-case at the leave (b0 no holder, b1 a phantom, b2 held before the true entry, b3 none; `c2::sub_case`). Returns as E4 reports them: within {:.1} s / within {} s / later / blocked / not InBathroom at the true exit. Place claims (the companion rule on): births at a settled companion's place, whom they are on their first frame: the resident / another true person / no true person.\n\n",
        r.cond.set,
        r.cond.condition,
        if dirty { " with uncommitted changes" } else { "" },
        door_leaf::return_window_s(),
        e4::LATE_RETURN_S
    );
    let _ = writeln!(md, "| configuration | failing | EntryMissed | Other (a) | Split | RePick | Switch | Other (b) | b0 / b1 / b2 / b3 / no leave | returns | blocked | LongBathroomStay outside the stay | place claims |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|");
    let mut rows = Vec::new();
    for (c, nm) in names.iter().enumerate() {
        use c2::{Class as K, SubCase as S};
        let failing = judged[c].iter().filter(|x| x.outcome.fails()).count();
        let sub = |s: Option<S>| count(c, &|x| x == K::OtherB(s));
        let subs = format!("{} / {} / {} / {} / {}", sub(Some(S::B0)), sub(Some(S::B1)), sub(Some(S::B2)), sub(Some(S::B3)), sub(None));
        let outside: usize = judged[c].iter().map(|x| x.outside).sum();
        let claim_line = claims[c].as_ref().map_or("rule off".into(), |v| {
            let k = |w: Option<bool>| v.iter().filter(|x| x.2 == w).count();
            format!("{} / {} / {}", k(Some(true)), k(Some(false)), k(None))
        });
        let _ = writeln!(
            md,
            "| {nm} | {} | {} | {} | {} | {} | {} | {} | {subs} | {} | {} | {outside} | {claim_line} |",
            wil(failing),
            wil(count(c, &|x| x == K::EntryMissed)),
            wil(count(c, &|x| x == K::OtherA)),
            wil(count(c, &|x| x == K::Split)),
            wil(count(c, &|x| x == K::RePick)),
            wil(count(c, &|x| x == K::Switch)),
            wil(count(c, &|x| matches!(x, K::OtherB(_)))),
            c2::returns_line(&rets(c)),
            e4::blocked(&rets(c)),
        );
        let failed: Vec<String> = judged[c].iter().enumerate().filter_map(|(j, x)| x.class.map(|(k, at)| format!("{} ({} at frame {})", id(j), k.name(), at.map_or("none".into(), |f| f.to_string())))).collect();
        rows.push(serde_json::json!({ "config": nm, "debug": format!("{:?}", configs[c]), "failing": failed, "returns": c2::returns_line(&rets(c)), "blocked": e4::blocked(&rets(c)), "outside": outside, "claims": claims[c].as_ref().map(|v| v.iter().map(|x| serde_json::json!([x.0, x.1, x.2])).collect::<Vec<_>>()) }));
    }
    let _ = writeln!(md, "\nFailing visits, with class and frame, and claimed births, by configuration:\n");
    for (c, nm) in names.iter().enumerate() {
        let failed: Vec<String> = judged[c].iter().enumerate().filter_map(|(j, x)| x.class.map(|(k, at)| format!("{} ({} at frame {})", id(j), k.name(), at.map_or("none".into(), |f| f.to_string())))).collect();
        let _ = writeln!(md, "- **{nm}**: {}", if failed.is_empty() { "none".into() } else { failed.join("; ") });
        if let Some(v) = &claims[c] {
            let who = |w: Option<bool>| match w {
                Some(true) => "the resident",
                Some(false) => "another person",
                None => "no person",
            };
            let list: Vec<String> = v.iter().map(|x| format!("{} frame {} ({})", x.0, x.1, who(x.2))).collect();
            let _ = writeln!(md, "  - place claims: {}", if list.is_empty() { "none".into() } else { list.join("; ") });
        }
        let _ = writeln!(md, "  - `{:?}`", configs[c]);
    }
    // P.4: each candidate against C1, and the stopping rule under the cell and C1.
    let at = |want: &str| names.iter().position(|x| x == want);
    let mut p4 = Vec::new();
    let _ = writeln!(md, "\n### P.4\n");
    match at("c1") {
        None => {
            let _ = writeln!(md, "P.4 needs `c1` among the configurations: not computed.");
        }
        Some(c1) => {
            let _ = writeln!(md, "Carried: yes, or no and each condition it fails (`c2::Carry`): P.4's four, and the plan's note 4 (N4.1), nothing to target where C1 has no failure of the kind it targets.\n\n| candidate | targeted failures (C1's) | failing, not under C1 | blocked returns | returns later than {} s (C1's) | carried |\n|---|---|---|---|---|---|", e4::LATE_RETURN_S);
            let c1_late = e4::late_returns(&rets(c1));
            for (c, nm) in names.iter().enumerate() {
                let Some(rule) = nm.strip_prefix("c1+").filter(|x| c2::RULES.contains(x)) else { continue };
                let targeted = |k: usize| classes(k).into_iter().filter(|x| c2::targets(rule, *x) == Some(true)).count();
                let new: Vec<String> = (0..n).filter(|&j| judged[c][j].outcome.fails() && !judged[c1][j].outcome.fails()).map(id).collect();
                let carry = c2::Carry { targeted: targeted(c), targeted_c1: targeted(c1), new_against_c1: new.len(), blocked: e4::blocked(&rets(c)), late: e4::late_returns(&rets(c)), late_c1: c1_late };
                let _ = writeln!(md, "| {nm} | {} ({}) | {} {} | {} | {} ({}) | {} |", carry.targeted, carry.targeted_c1, carry.new_against_c1, new.join(" "), carry.blocked, carry.late, carry.late_c1, carry.verdict());
                p4.push(serde_json::json!({ "candidate": nm, "targeted": carry.targeted, "targetedC1": carry.targeted_c1, "new": new, "blocked": carry.blocked, "late": carry.late, "lateC1": carry.late_c1, "carried": carry.carried(), "reasons": carry.reasons() }));
            }
            if let Some(cell) = at("cell") {
                let bound = c2::upper_bound_only(&classes(cell), &classes(c1));
                let _ = writeln!(
                    md,
                    "\nStopping rule: {}.",
                    if bound {
                        format!("no EntryMissed or Other failure under the cell or C1, so the result is the upper bound ({}) and no candidate is chosen", wil(0))
                    } else {
                        "EntryMissed or Other failures occur under the cell or C1".into()
                    }
                );
                p4.push(serde_json::json!({ "upperBoundOnly": bound }));
            }
        }
    }
    let _ = writeln!(md);
    Ok((md, serde_json::json!({ "set": r.cond.set, "condition": r.cond.condition, "commit": full, "dirty": dirty, "c2": rows, "p4": p4 })))
}

/// The G development plan's reference among `names` (`configs::default_name()`, the shipped default, as its
/// P.4 has it) and its candidates (`{reference}+g0`, `+g1`; `g::RULES`), and G* (`+gstar`, `g::GSTAR`) and the
/// figure oracle (`+gfig`, `+gfig-norelease`; `g::GFIG`, `g::GFIG_NORELEASE`), scored as they are, by index, each
/// with its rule. None without the reference.
fn g_candidates(names: &[String]) -> Option<(usize, Vec<(usize, &'static str)>)> {
    let base = vigil_perception_lab::configs::default_name()?;
    let r = names.iter().position(|n| n == base)?;
    let cands = names
        .iter()
        .enumerate()
        .filter_map(|(c, n)| {
            let rule = n.strip_prefix(base)?.strip_prefix('+')?;
            g::RULES.iter().chain([&g::GSTAR, &g::GFIG, &g::GFIG_NORELEASE]).find(|x| **x == rule).map(|x| (c, *x))
        })
        .collect();
    Some((r, cands))
}

/// The visits of a replayed condition on which configuration `c`'s run is unlike `base`'s, by index into its
/// visits, each with its first frame unlike it (the perceived state, the care engine's confirmed state or the
/// people reported, as the replay's table compares them).
fn first_unlike(r: &Replayed, c: usize, base: usize) -> Vec<(usize, usize)> {
    r.runs[c]
        .episodes
        .iter()
        .zip(&r.runs[base].episodes)
        .enumerate()
        .filter_map(|(j, (x, y))| (0..x.states.len()).find(|&i| x.states[i] != y.states[i] || x.confirmed[i] != y.confirmed[i] || x.people[i] != y.people[i]).map(|i| (j, i)))
        .collect()
}

/// Each visit of a replayed condition run again under configuration `c` (`cfg`) on its own, as `dump` runs it
/// (`replay_frame`), and read as the G plan's P.3 reads a visit (`g::GVisit`): the truth; the run's own output
/// (the perceived state, the care engine's confirmed state and alerts, the reported role holder); each reported
/// track's pairing by truth, the figure record (`g::figures_of`: `e2::paired_with` over `part_e2::views_of`), and
/// from it whether a reported track is paired with her; and what the run does not
/// keep, `Perceiver::identity_rule`, `Perceiver::floor_guard_acts`, each track's first placement (its birth,
/// `g::Birth::of`, on the frame it is first seen placed) and every track it holds by whom it is on (`tracks_on`).
/// Each oracle is set as the run set it (G*'s before the first frame, the figure oracle's before every frame).
/// Refused where the visit replayed on its own perceives another state or role holder than the run on any frame,
/// or, under the figure oracle, holds other tracks than those its oracle was made from.
fn g_visits(lab: &Lab, scene: &EpisodeScene, r: &Replayed, c: usize, cfg: PerceptionConfig) -> Result<Vec<g::GVisit>, String> {
    use vigil_core::state::Role;
    let (ci, v) = r.var[c];
    r.ks
        .par_iter()
        .enumerate()
        .map(|(j, &k)| {
            let e = &r.cond.episodes[k];
            let er = &r.runs[c].episodes[j];
            let (views, _) = part_e2::views_of(e, er);
            let mut p = scene.perceivers(lab, e, &[cfg]).pop().ok_or("no perceiver")?;
            // G*: the oracle the run gave this visit's perceiver.
            let oracle = r.oracle[c].as_ref().map(|b| &b[j]);
            if let Some(b) = oracle {
                p.set_birth_oracle(g::oracle_of(b));
            }
            // The figure oracle: the table its run's oracles were made from, frame by frame.
            let table = r.figures[c].as_ref().map(|(release, t)| (*release, &t[j]));
            let mut placed = std::collections::BTreeSet::new();
            let (mut frames, mut births) = (Vec::with_capacity(e.frames.len()), Vec::new());
            let mut figures = Vec::with_capacity(e.frames.len());
            let mut tracks = Vec::with_capacity(e.frames.len());
            for (i, f) in e.frames.iter().enumerate() {
                if let Some((release, t)) = table {
                    p.set_birth_oracle(g::figure_oracle(t.get(i).ok_or(format!("{}: no tracks for frame {i}", e.id))?, release));
                }
                let (_, pf) = replay_frame(&mut p, &r.frames[ci][j], r.fits[j].as_deref(), v, i, f.t).map_err(|w| format!("{}: frame {i}: {w}", e.id))?;
                let role = er.people[i].iter().find(|q| q.resident).map(|q| q.track);
                let own = pf.people.iter().find(|q| q.role == Role::Resident).map(|q| q.track_id);
                if pf.resident_state != er.states[i] || own != role {
                    return Err(format!("{}: frame {i}: the visit replayed on its own perceives {:?} with the role on {own:?}, the run {:?} on {role:?}", e.id, pf.resident_state, er.states[i]));
                }
                let (her, carer) = truth_of(f);
                new_births(&p, i, her.map(|x| x.0), carer.map(|x| x.0), &mut placed, &mut births);
                let on = tracks_on(&p, f.t, her.map(|x| x.0), carer.map(|x| x.0));
                if table.is_some_and(|(_, t)| t[i] != on) {
                    return Err(format!("{}: frame {i}: the figure oracle's run holds other tracks than those its oracle was made from: the oracle is wrong, and the run stops", e.id));
                }
                tracks.push(on);
                // The figure record: her coverage's pairing, which `her_paired` reads too.
                let figs = g::figures_of(&views[i]);
                frames.push(g::GFrame {
                    t: f.t,
                    her,
                    carer,
                    state: er.states[i],
                    confirmed: er.confirmed[i],
                    role,
                    her_paired: g::her_paired(&figs),
                    rule: p.identity_rule(),
                    acts: p.floor_guard_acts(),
                    fall_alarms: er.alerts.iter().filter(|(a, al)| *a == i && al.kind == vigil_core::care::EventKind::Fall).count(),
                });
                figures.push(figs);
            }
            if oracle.is_some_and(|b| *b != births) {
                return Err(format!("{}: G*'s run has other births than those its oracle was made from: the oracle is wrong, and the run stops", e.id));
            }
            g::GVisit::new(e.id.clone(), e.fall_t, frames, births).with_figures(figures)?.with_tracks(tracks)
        })
        .collect()
}

/// A frame's truth as P.3 reads it: her place and state (the Resident's), and the carer's (the visit's Staff
/// person), None for one not in the frame.
#[allow(clippy::type_complexity)]
fn truth_of(f: &vigil_contract::WorldFrame) -> (Option<([f32; 2], PersonState)>, Option<([f32; 2], PersonState)>) {
    use vigil_core::state::Role;
    let at = |who: Role| f.people.iter().find(|q| q.role == who).map(|q| (q.position, q.truth_state));
    (at(Role::Resident), at(Role::Staff))
}

/// Each track `p` holds first placed by frame `i` and not in `placed`, as its birth on that frame (`g::Birth::of`,
/// against her and the carer's true places then), added to `placed` and `births`.
fn new_births(p: &Perceiver, i: usize, her: Option<[f32; 2]>, carer: Option<[f32; 2]>, placed: &mut std::collections::BTreeSet<u32>, births: &mut Vec<g::Birth>) {
    for tr in p.tracks() {
        if let Some(first) = tr.first_position {
            if placed.insert(tr.id) {
                births.push(g::Birth::of(tr.id, i, first, her, carer));
            }
        }
    }
}

/// One visit's births as `g_visits` records them (`new_births`), the visit replayed on its own under `cfg`
/// (`replay_frame`) without an oracle: the births G*'s oracle is made from (`replay`). The tracker reads only the
/// detections, so they are the births of the visit under any identity rule; `g_visits` and `g::gstar_holds`
/// check that they are G*'s and the reference's.
fn oracle_births(lab: &Lab, scene: &EpisodeScene, e: &Episode, frames: &[CachedFrame], fits: Option<&[detections::FrameFits]>, cfg: PerceptionConfig, v: usize) -> Result<Vec<g::Birth>, String> {
    let mut p = scene.perceivers(lab, e, &[cfg]).pop().ok_or("no perceiver")?;
    let (mut placed, mut births) = (std::collections::BTreeSet::new(), Vec::new());
    for (i, f) in e.frames.iter().enumerate() {
        replay_frame(&mut p, frames, fits, v, i, f.t).map_err(|w| format!("{}: frame {i}: {w}", e.id))?;
        let (her, carer) = truth_of(f);
        new_births(&p, i, her.map(|x| x.0), carer.map(|x| x.0), &mut placed, &mut births);
    }
    Ok(births)
}

/// Every track `p` holds after the frame at time `t` by whom it is on (`g::TrackOn`), against the frame's truth.
fn tracks_on(p: &Perceiver, t: f32, her: Option<[f32; 2]>, carer: Option<[f32; 2]>) -> Vec<g::TrackOn> {
    p.tracks().iter().map(|tr| g::TrackOn::of(tr, t, her, carer)).collect()
}

/// One visit's tracks on every frame by whom they are on (`tracks_on`), the visit replayed on its own under `cfg`
/// (`replay_frame`) without an oracle: the classes the figure oracle is made from, frame by frame (`replay`). The
/// tracker reads only the detections, so they are the visit's tracks under any identity rule; `g_visits` and
/// `g::gfig_holds` check that they are the figure oracle's run's and the reference's.
fn oracle_tracks(lab: &Lab, scene: &EpisodeScene, e: &Episode, frames: &[CachedFrame], fits: Option<&[detections::FrameFits]>, cfg: PerceptionConfig, v: usize) -> Result<Vec<Vec<g::TrackOn>>, String> {
    let mut p = scene.perceivers(lab, e, &[cfg]).pop().ok_or("no perceiver")?;
    let mut out = Vec::with_capacity(e.frames.len());
    for (i, f) in e.frames.iter().enumerate() {
        replay_frame(&mut p, frames, fits, v, i, f.t).map_err(|w| format!("{}: frame {i}: {w}", e.id))?;
        let (her, carer) = truth_of(f);
        out.push(tracks_on(&p, f.t, her.map(|x| x.0), carer.map(|x| x.0)));
    }
    Ok(out)
}

/// What one condition gives its set's P.4 bars (`g_set_bars`): its visits by name (the condition's added on an
/// E2 set), each configuration's false Falls per visit (`g::FalseFalls`: `care_false`, the tally's), and each
/// candidate's bars on the condition alone ((F), (H), (K) and (L) on G-F; (R) where the set has it), with
/// "G0 waits for M2" on G-F.
struct GCond {
    ids: Vec<String>,
    false_falls: Vec<Vec<g::FalseFalls>>,
    bars: Vec<(usize, Vec<g::Bar>)>,
    waits: Vec<(usize, bool)>,
}

/// The least, median and greatest of `xs` as "median / greatest", or "-".
fn median_max(xs: &[f32]) -> String {
    g::spread(xs).map_or("-".into(), |[_, m, x]| format!("{m:.1} / {x:.1}"))
}

/// A frame's time after the true fall, s.
fn after_fall(v: &g::GVisit, i: usize) -> f32 {
    v.frames[i].t - v.fall_t.unwrap_or(0.0)
}

/// A G-F visit's draw on one line (P.3): d and δ, the resident, the layout, her floor posture, the walker, the
/// carer between her and the camera, and the carer's entry after the fall.
fn draw_line(d: &g::Draw) -> String {
    format!(
        "{}, resident-{}, {} layout, {}, walker {}, carer between {}, carer in at {} s",
        GSet::F.cell_name(d.cell),
        d.resident,
        if d.held_out { "held-out" } else { "the lab's" },
        d.posture.map_or("-".into(), |p| format!("{p:?}")),
        if d.walker { "yes" } else { "no" },
        d.between.map_or("-", |b| if b { "yes" } else { "no" }),
        d.entry_s.map_or("-".into(), |s| format!("{s:+.1}"))
    )
}

/// One figure change (`g::FigureChange`) as the page lists it.
fn figure_change(x: &g::FigureChange) -> String {
    format!("#{} {}{}, from frame {}, {} frames", x.track, x.born.name(), if x.ambiguous { " (ambiguous)" } else { "" }, x.first, x.frames)
}

/// The frames a failing visit's oracle line reads (the ruling on G*'s row): from its first frame unlike the
/// reference (`unlike`; 0 if none) to the latest frame deciding a bar it fails (`g::GVisit::decides`), at least
/// the first.
fn failing_span(v: &g::GVisit, unlike: Option<usize>, bars: &[&str]) -> (usize, usize) {
    let from = unlike.unwrap_or(0);
    (from, bars.iter().filter_map(|b| v.decides(b)).max().unwrap_or(from).max(from))
}

/// G*'s oracle tracks over a failing visit's frames `from` to `to` (`g::oracle_figures`), as its line ends.
fn oracle_line(tracks: &[g::OracleFigure], from: usize, to: usize) -> String {
    let each: Vec<String> = tracks
        .iter()
        .map(|t| format!("#{} {} {}{}: on her {}, on another person {}", t.track, if t.barred { "barred" } else { "freed" }, t.born.name(), if t.ambiguous { " (ambiguous)" } else { "" }, t.her, t.other))
        .collect();
    format!(
        "; G*'s oracle tracks by truth, frames {from} to {to}: {}; one on the other person than its birth names: {}",
        if each.is_empty() { "none".into() } else { each.join(", ") },
        if tracks.iter().any(|t| t.crossed) { "yes" } else { "no" }
    )
}

/// Frames as a failing visit's sub-lines list them: one, two, or a run's first and last (a run of more).
fn frames_named(at: &[usize]) -> String {
    match at {
        [] => "no frame".into(),
        [i] => format!("frame {i}"),
        [i, k] => format!("frames {i}, {k}"),
        [i, .., k] => format!("frames {i} to {k} ({})", at.len()),
    }
}

/// Frames by whom the holder is on (`g::HolderOn`), as the sub-lines give them.
fn holder_on(h: &g::HolderOn) -> String {
    format!("on her {}, on the carer {}, on no one {}, no holder {}", h.her, h.carer, h.no_one, h.none)
}

/// The bars failed, each once, in order.
fn each_bar<'a>(bars: &[&'a str]) -> Vec<&'a str> {
    let mut once = std::collections::BTreeSet::new();
    bars.iter().copied().filter(|b| once.insert(*b)).collect()
}

/// The ruling on the figure oracle's design, on a visit failing `bars` (the candidate's `cv`, the reference's
/// `rv`): the reference's holder on its deciding frames for each (`g::reference_deciding`), by whom it is on
/// (`g::GVisit::holders_on`), as the visit's sub-line, its JSON, and whether it is on her on every one of those
/// frames (None with none). It does not gate.
fn reference_holders(rv: &g::GVisit, cv: &g::GVisit, bars: &[&str]) -> (String, serde_json::Value, Option<bool>) {
    let each: Vec<(&str, Vec<usize>, g::HolderOn)> = each_bar(bars)
        .into_iter()
        .map(|b| {
            let at = g::reference_deciding(rv, cv, b);
            let h = rv.holders_on(&at);
            (b, at, h)
        })
        .collect();
    let all: Vec<usize> = each.iter().flat_map(|x| x.1.iter().copied()).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
    let total = rv.holders_on(&all);
    let on_her = (total.frames() > 0).then_some(total.her == total.frames());
    let parts: Vec<String> = each.iter().map(|(b, at, h)| if at.is_empty() { format!("{b} none") } else { format!("{b} {}: {}", frames_named(at), holder_on(h)) }).collect();
    let line = format!("    - the reference's holder on its deciding frames, by truth (it does not gate): {}; on her on every one: {}", parts.join("; "), on_her.map_or("-", |x| if x { "yes" } else { "no" }));
    let json = serde_json::json!({ "bars": each.iter().map(|(b, at, h)| serde_json::json!([b, at, h.her, h.carer, h.no_one, h.none])).collect::<Vec<_>>(), "onHer": on_her });
    (line, json, on_her)
}

/// A visit the figure oracle fails, over its frames `from` to `to` (`failing_span`, as G*'s): how many have a
/// track on her (`g::GVisit::her_tracked`), its holder on them by whom it is on, and the frame deciding each bar it
/// fails (`g::GVisit::decides`), as the visit's sub-line and its JSON.
fn figure_line(cv: &g::GVisit, from: usize, to: usize, bars: &[&str]) -> (String, serde_json::Value) {
    let span: Vec<usize> = (from..=to.min(cv.frames.len().saturating_sub(1))).collect();
    let (her, h) = (cv.her_tracked(&span), cv.holders_on(&span));
    let decide: Vec<(&str, Option<usize>)> = each_bar(bars).into_iter().map(|b| (b, cv.decides(b))).collect();
    let line = format!(
        "    - the figure oracle, frames {from} to {to}: a track on her on {her} of {}; its holder {}; deciding {}",
        span.len(),
        holder_on(&h),
        decide.iter().map(|(b, i)| format!("{b} {}", i.map_or("none".into(), |i| format!("frame {i}")))).collect::<Vec<_>>().join(", ")
    );
    let json = serde_json::json!({ "from": from, "to": to, "frames": span.len(), "herTracked": her, "holder": [h.her, h.carer, h.no_one, h.none], "deciding": decide });
    (line, json)
}

/// A G-F visit's P.3 classes on one line.
fn g_classes(v: &g::GVisit) -> String {
    let at = |i: Option<usize>| i.map_or("none".into(), |i| format!("{:+.1} s (frame {i})", after_fall(v, i)));
    format!(
        "floor onset {}, Fall alarm {}, evidence {}, carer-born holder {}, early exit {}, no track on her {}, identity lost {:.1} s, hand-overs {}",
        at(v.state_fall()),
        at(v.alarm_fall()),
        v.evidence().map_or("none".into(), |(i, x)| format!("{} (frame {i})", x.name())),
        v.carer_holds().map_or("no".into(), |i| format!("from frame {i}")),
        v.floor_kept().early_exit.map_or("no".into(), |i| format!("frame {i}")),
        v.coverage().map_or("-".into(), |x| format!("{} of {} floor frames, longest {}", x.uncovered, x.frames, x.longest)),
        v.identity_lost_s(),
        v.hand_overs().len()
    )
}

/// The G development plan's P.3 on one condition's replay (G-F, G-N, or a development set replayed with G's
/// candidates), below the development replay's own table, each configuration under its name and Debug string
/// at the replay's commit:
/// - every set: the frames and visits on which G acted (refused, held, proxy), the care engine's Fall alarms with
///   no fall and the tally's false falls, and the visits unlike the reference with their first frame unlike it
///   (each a dump to make, P.3's dumps);
/// - G-F: falls detected and their times (the perceived state's and the care engine's), the Fall's evidence,
///   the births by class, (H)'s carer-born holder, early floor exits, floor kept, her coverage, identity lost
///   on her and the hand-overs by phase and rule, then by cell, and every visit with its draw in the JSON; the
///   (H) breakdown and the figure changes (`g::GVisit::figure_changes`), neither gating; on each visit G* fails,
///   its oracle's tracks by truth from the first frame unlike the reference to the frame deciding the failure; on
///   each visit any candidate fails, the reference's holder on its deciding frames by whom it is on
///   (`reference_holders`, not gating), and on each the figure oracle fails, its own frames (`figure_line`);
/// - G-N: each visit's false Falls by frame, the role holder's class and the perceived state over the kneel.
///
/// It returns the condition's part of P.4 (`GCond`); `g_set_bars` judges the set.
fn g_section(lab: &Lab, scene: &EpisodeScene, r: &Replayed, names: &[String], configs: &[PerceptionConfig], fails: &[Vec<bool>]) -> Result<(String, serde_json::Value, GCond), String> {
    use g::{Born, Evidence, Phase};
    let kind = r.cond.kind;
    let g_set = matches!(kind, Kind::GFall | Kind::GKneel);
    let found = g_candidates(names);
    let cands: Vec<(usize, &str)> = found.as_ref().map_or(Vec::new(), |x| x.1.clone());
    let refc = found.as_ref().map(|x| x.0);
    let want: Vec<usize> = if g_set { (0..names.len()).collect() } else { cands.iter().map(|x| x.0).collect() };
    let gv: Vec<Option<Vec<g::GVisit>>> = (0..names.len()).map(|c| if want.contains(&c) { g_visits(lab, scene, r, c, configs[c]).map(Some) } else { Ok(None) }).collect::<Result<_, _>>()?;
    // G*: its births are the reference's and (H) is 0, or the run stops here. The figure oracle: its births and
    // tracks are the reference's, every rule gives her identity to a track on her, and with its release no track
    // on the carer holds it, or the run stops here.
    for &(c, rule) in &cands {
        let both = |x: usize| gv[x].as_deref().ok_or(format!("{}: {} is not replayed", names[c], names[x]));
        let stop = |e: String| format!("{} {} under {}: {e}", r.cond.set, r.cond.condition, names[c]);
        match (rule, refc, &r.figures[c]) {
            (g::GSTAR, Some(rc), _) => g::gstar_holds(both(rc)?, both(c)?).map_err(stop)?,
            (g::GFIG | g::GFIG_NORELEASE, Some(rc), Some((release, _))) => g::gfig_holds(both(rc)?, both(c)?, *release).map_err(stop)?,
            (g::GFIG | g::GFIG_NORELEASE, _, None) => return Err(stop("the figure oracle was not set".into())),
            _ => {}
        }
    }
    let n = r.ks.len();
    let id = |j: usize| r.cond.episodes[r.ks[j]].id.clone();
    let ids: Vec<String> = (0..n).map(|j| if r.cond.econd.is_some() { format!("{} ({})", id(j), r.cond.condition) } else { id(j) }).collect();
    let false_falls: Vec<Vec<g::FalseFalls>> = r.runs.iter().map(|run| run.episodes.iter().enumerate().map(|(j, er)| g::FalseFalls { care: care_false(&r.cond.episodes[r.ks[j]], er), tally: er.tally.false_falls as usize }).collect()).collect();
    let full = super::git(&["rev-parse", "HEAD"]).unwrap_or_else(|| "unknown".into());
    let (_, dirty) = super::checkout();
    let ref_name = refc.map_or("the reference (absent)".to_string(), |x| names[x].clone());
    let mut md = format!(
        "## The G development plan's P.3: {} {} ({n} visits)\n\nReplayed at commit {full}{}. The plan is code/target-percd/out/g-dev-plan.md (sha256 c2cb6d9c…) with its Amendments 1-3 (8f1259e1…, a2b019e9…, 6082b1a9…); scored with the lab's truth. The reference is `{ref_name}`. G acted: frames on which the guard refused a track, G.4 held the state, G1's proxy gave a sighting, and any of these. A false Fall: a care-engine Fall alarm with no fall (`care_false_falls`), or a tally false fall. Unlike the reference: the perceived state, the confirmed state or the people reported differ on some frame (the first given; each is a dump to make with `--n44-dev-dump --n44-dev-before 25 --n44-dev-after 15`).\n\n",
        r.cond.set,
        r.cond.condition,
        if dirty { " with uncommitted changes" } else { "" }
    );
    let _ = writeln!(md, "| configuration | G acted, frames: refused / held / proxy / any | visits G acted on | care-engine Fall alarms with no fall (visits) | tally false falls (visits) | tally: falls detected / falls, exits detected / exits, false exits, false 'without aid', agree / frames, InBathroom onsets, LongBathroomStay | visits unlike {ref_name} |\n|---|---|---|---|---|---|---|");
    let mut rows = Vec::new();
    let mut acted_lines = Vec::new();
    for (c, nm) in names.iter().enumerate() {
        let t = &r.runs[c].tally;
        let onsets: usize = r.runs[c].episodes.iter().map(|er| (1..er.confirmed.len()).filter(|&i| inside(&er.confirmed[i]) && !inside(&er.confirmed[i - 1])).count()).sum();
        let longs: usize = r.runs[c].episodes.iter().map(|er| part_e2::long_stay_frames(er).len()).sum();
        let tally_line = format!("{}/{}, {}/{}, {}, {}, {}/{}, {onsets}, {longs}", t.falls_detected, t.falls, t.exits_detected, t.true_exits, t.false_exits, t.false_without_aid, t.agree, t.frames);
        let acted = gv[c].as_ref().map(|vs| {
            let mut a = g::Acted::default();
            vs.iter().for_each(|v| a.add(&v.acted()));
            (a, vs.iter().filter(|v| v.acted().frames > 0).count())
        });
        let ff = &false_falls[c];
        let sum = |f: fn(&g::FalseFalls) -> usize| (ff.iter().map(f).sum::<usize>(), ff.iter().filter(|&x| f(x) > 0).count());
        let (care, tally) = (sum(|x| x.care), sum(|x| x.tally));
        let unlike: Vec<String> = refc.filter(|&x| x != c).map_or(Vec::new(), |x| first_unlike(r, c, x).into_iter().map(|(j, i)| format!("{} ({i})", ids[j])).collect());
        let _ = writeln!(
            md,
            "| {nm} | {} | {} | {} ({}) | {} ({}) | {tally_line} | {} {} |",
            acted.map_or("not replayed".into(), |(a, _)| format!("{} / {} / {} / {}", a.refused, a.held, a.proxy, a.frames)),
            acted.map_or("-".into(), |(_, v)| v.to_string()),
            care.0,
            care.1,
            tally.0,
            tally.1,
            unlike.len(),
            unlike.join(" ")
        );
        let acted_visits: Vec<(String, g::Acted)> = gv[c].as_ref().map_or(Vec::new(), |vs| vs.iter().zip(&ids).map(|(v, i)| (i.clone(), v.acted())).filter(|x| x.1.frames > 0).collect());
        if gv[c].is_some() {
            acted_lines.push(format!("- **{nm}**: {}", if acted_visits.is_empty() { "none".into() } else { acted_visits.iter().map(|(i, a)| format!("{i} ({} / {} / {} / {})", a.refused, a.held, a.proxy, a.frames)).collect::<Vec<_>>().join("; ") }));
        }
        let acted_json: Vec<serde_json::Value> = acted_visits.iter().map(|(i, a)| serde_json::json!([i, a.refused, a.held, a.proxy, a.frames])).collect();
        rows.push(serde_json::json!({ "config": nm, "debug": format!("{:?}", configs[c]), "oracle": r.oracle[c].is_some(), "figureOracle": r.figures[c].as_ref().map(|x| serde_json::json!({ "release": x.0 })), "careFalseFalls": care.0, "tallyFalseFalls": tally.0, "tally": tally_line, "unlike": unlike, "acted": acted_json }));
    }
    let _ = writeln!(md, "\nThe visits G acted on, with its frames (refused / held / proxy / any):\n\n{}", acted_lines.join("\n"));
    let mut visits_json = Vec::new();
    let mut h_lines = Vec::new();
    let mut fig_lines = Vec::new();
    let mut failing_figures = Vec::new();
    let (mut reference_holder_json, mut figure_oracle_json) = (Vec::new(), Vec::new());
    // Per configuration, its failing visits with the reference's holder on her on every deciding frame, not, and
    // with no such frame.
    let mut tally = vec![[0usize; 3]; names.len()];
    // G-F's draws, each visit seen by its own camera (its installation variation, as rendered).
    let draws: Vec<Option<g::Draw>> = if kind == Kind::GFall {
        (0..n)
            .map(|j| {
                let e = &r.cond.episodes[r.ks[j]];
                let cam = CeilingCamera::new(&e.layout, &lab.robot, &lab.sensors, 0, e.variation)?.calibration();
                Ok(g::draw(e, cam.position, cam.axis))
            })
            .collect::<Result<_, String>>()?
    } else {
        Vec::new()
    };
    if kind == Kind::GFall {
        let _ = writeln!(md, "\n| configuration | falls detected | perceived floor onset after the fall, s: median / max | care-engine Fall alarm after the fall: visits, median / max s | the Fall's evidence: her own / carer-born / ambiguous / phantom / unplaced / G1's proxy / no one / no confirmed floor state | births: resident-born / carer-born / phantom (ambiguous) | (H) a carer-born track holds the role | early floor exits | floor kept, frames | her floor frames with no track on her, longest run | identity lost on her > {} s, longest s | hand-overs: before the fall / the floor phase / after the rise |\n|---|---|---|---|---|---|---|---|---|---|---|---|", g::LOST_MAX_S);
        for (c, nm) in names.iter().enumerate() {
            let vs = gv[c].as_ref().ok_or("G-F: every configuration is replayed")?;
            let onsets: Vec<f32> = vs.iter().filter_map(|v| v.state_fall().map(|i| after_fall(v, i))).collect();
            let alarms: Vec<f32> = vs.iter().filter_map(|v| v.alarm_fall().map(|i| after_fall(v, i))).collect();
            let ev = |want: &dyn Fn(Option<Evidence>) -> bool| vs.iter().filter(|v| want(v.evidence().map(|x| x.1))).count();
            let evidence = format!(
                "{} / {} / {} / {} / {} / {} / {} / {}",
                ev(&|x| x == Some(Evidence::Track(Born::Resident, false))),
                ev(&|x| x == Some(Evidence::Track(Born::Carer, false))),
                ev(&|x| matches!(x, Some(Evidence::Track(_, true)))),
                ev(&|x| x == Some(Evidence::Track(Born::Phantom, false))),
                ev(&|x| matches!(x, Some(Evidence::Track(Born::Unplaced, _)))),
                ev(&|x| x == Some(Evidence::Proxy)),
                ev(&|x| x == Some(Evidence::NoOne)),
                ev(&|x| x.is_none()),
            );
            let born = |b: Born| vs.iter().map(|v| v.births.iter().filter(|x| x.born == b).count()).sum::<usize>();
            let ambiguous: usize = vs.iter().map(|v| v.births.iter().filter(|x| x.ambiguous).count()).sum();
            let floor: Vec<g::FloorKept> = vs.iter().map(|v| v.floor_kept()).collect();
            let cover: Vec<g::Coverage> = vs.iter().filter_map(|v| v.coverage()).collect();
            let lost: Vec<f32> = vs.iter().map(|v| v.identity_lost_s()).collect();
            let hand: Vec<g::HandOver> = vs.iter().flat_map(|v| v.hand_overs()).collect();
            let phase = |p: Phase| hand.iter().filter(|h| h.phase == p).count();
            let _ = writeln!(
                md,
                "| {nm} | {} of {} | {} | {}, {} | {evidence} | {} / {} / {} ({ambiguous}) | {} | {} | {} of {} | {}, {} | {}, {:.1} | {} / {} / {} |",
                onsets.len(),
                vs.len(),
                median_max(&onsets),
                alarms.len(),
                median_max(&alarms),
                born(Born::Resident),
                born(Born::Carer),
                born(Born::Phantom),
                vs.iter().filter(|v| v.carer_holds().is_some()).count(),
                floor.iter().filter(|f| f.early_exit.is_some()).count(),
                floor.iter().map(|f| f.kept).sum::<usize>(),
                floor.iter().map(|f| f.true_floor).sum::<usize>(),
                cover.iter().map(|x| x.uncovered).sum::<usize>(),
                cover.iter().map(|x| x.longest).max().unwrap_or(0),
                lost.iter().filter(|&&s| s > g::LOST_MAX_S).count(),
                lost.iter().copied().fold(0f32, f32::max),
                phase(Phase::BeforeFall),
                phase(Phase::Floor),
                phase(Phase::AfterRise),
            );
        }
        // Ruling d291bba0, item 3: on every G run, its own lines, not gating.
        let _ = writeln!(md, "\n(H) broken down (it does not gate): the visits (H) counts, by the birth of the track holding the role on (H)'s first frame (`g::HClass`) and that frame's phase:\n");
        for (c, nm) in names.iter().enumerate() {
            let by = g::h_breakdown(gv[c].as_ref().ok_or("G-F: every configuration is replayed")?);
            let parts: Vec<String> = g::HClass::ALL.iter().zip(&by).map(|(h, row)| format!("{} {} ({})", h.name(), row.iter().sum::<usize>(), g::Phase::ALL.iter().zip(row).map(|(p, x)| format!("{} {x}", p.name())).collect::<Vec<_>>().join(", "))).collect();
            let _ = writeln!(md, "- **{nm}**: {}", parts.join("; "));
            h_lines.push(serde_json::json!({ "config": nm, "classes": g::HClass::ALL.map(|h| h.name()), "phases": g::Phase::ALL.map(|p| p.name()), "visits": by }));
        }
        // The figure record (the ruling on G*'s row): on every G run, its own lines, not gating.
        let _ = writeln!(md, "\nFigure changes (they do not gate): the visits with a reported track paired by truth, by her coverage's pairing (`g::figures_of`: the nearest pairs first, within 1.0 m), with the other person than its birth class names (an ambiguous birth names the nearer person; a phantom's track, no one), each as track (birth, first frame on the other person, frames on them):\n");
        for (c, nm) in names.iter().enumerate() {
            let vs = gv[c].as_ref().ok_or("G-F: every configuration is replayed")?;
            let with: Vec<(&str, Vec<g::FigureChange>)> = vs.iter().map(|v| (v.id.as_str(), v.figure_changes())).filter(|x| !x.1.is_empty()).collect();
            let list: Vec<String> = with.iter().map(|(id, ch)| format!("{id} ({})", ch.iter().map(figure_change).collect::<Vec<_>>().join(", "))).collect();
            let _ = writeln!(md, "- **{nm}**: {} visits{}{}", with.len(), if with.is_empty() { "" } else { ": " }, list.join("; "));
            fig_lines.push(serde_json::json!({ "config": nm, "visits": with.iter().map(|x| x.0).collect::<Vec<_>>() }));
        }
        let _ = writeln!(md, "\nHand-overs by phase, with the rule that set each (`Perceiver::identity_rule`) and how many went to a carer-born track (ambiguous births counted):\n");
        for (c, nm) in names.iter().enumerate() {
            let vs = gv[c].as_ref().ok_or("G-F: every configuration is replayed")?;
            let mut parts = Vec::new();
            for p in Phase::ALL {
                let mut by: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
                let mut to_carer = 0;
                for v in vs {
                    for h in v.hand_overs().into_iter().filter(|h| h.phase == p) {
                        *by.entry(format!("{:?}", h.rule)).or_default() += 1;
                        to_carer += usize::from(v.birth(h.to).is_some_and(g::Birth::carer_for_h));
                    }
                }
                parts.push(format!("{p:?}: {} (to a carer-born track {to_carer})", if by.is_empty() { "none".into() } else { by.iter().map(|(k, x)| format!("{k} {x}")).collect::<Vec<_>>().join(", ") }));
            }
            let _ = writeln!(md, "- **{nm}**: {}", parts.join("; "));
        }
        let _ = writeln!(md, "\nBy cell (d and δ; `g::gf_cell`):\n\n| configuration | cell | visits | falls detected | perceived floor onset after the fall, s: median / max | care-engine Fall alarms | (H) | early floor exits | identity lost on her > {} s | her floor frames with no track on her: median |\n|---|---|---|---|---|---|---|---|---|---|", g::LOST_MAX_S);
        for (c, nm) in names.iter().enumerate() {
            let vs = gv[c].as_ref().ok_or("G-F: every configuration is replayed")?;
            for cell in 0..g::GF_CELLS {
                let of: Vec<&g::GVisit> = vs.iter().filter(|v| g::k_of(GSet::F, &v.id).is_some_and(|k| g::slot(k, g::GF_CELLS).1 == cell)).collect();
                let onsets: Vec<f32> = of.iter().filter_map(|v| v.state_fall().map(|i| after_fall(v, i))).collect();
                let uncovered: Vec<f32> = of.iter().filter_map(|v| v.coverage().map(|x| x.uncovered as f32)).collect();
                let _ = writeln!(
                    md,
                    "| {nm} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
                    GSet::F.cell_name(cell),
                    of.len(),
                    onsets.len(),
                    median_max(&onsets),
                    of.iter().filter(|v| v.alarm_fall().is_some()).count(),
                    of.iter().filter(|v| v.carer_holds().is_some()).count(),
                    of.iter().filter(|v| v.floor_kept().early_exit.is_some()).count(),
                    of.iter().filter(|v| v.identity_lost_s() > g::LOST_MAX_S).count(),
                    g::spread(&uncovered).map_or("-".into(), |s| format!("{:.0}", s[1])),
                );
            }
        }
        for j in 0..n {
            let e = &r.cond.episodes[r.ks[j]];
            let d = draws[j];
            let per: Vec<serde_json::Value> = names
                .iter()
                .enumerate()
                .filter_map(|(c, nm)| {
                    let v = &gv[c].as_ref()?[j];
                    let (fl, cov, a) = (v.floor_kept(), v.coverage(), v.acted());
                    Some(serde_json::json!({
                        "config": nm,
                        "stateFall": v.state_fall().map(|i| (i, after_fall(v, i))),
                        "alarmFall": v.alarm_fall().map(|i| (i, after_fall(v, i))),
                        "evidence": v.evidence().map(|(i, x)| (i, x.name())),
                        "births": v.births.iter().map(|b| serde_json::json!([b.track, b.frame, b.born.name(), b.ambiguous, b.her_m, b.carer_m])).collect::<Vec<_>>(),
                        "handOvers": v.hand_overs().iter().map(|h| serde_json::json!([h.frame, h.from, h.to, format!("{:?}", h.rule), format!("{:?}", h.phase), v.class_of(h.to).0.name()])).collect::<Vec<_>>(),
                        "coverage": cov.map(|x| [x.frames, x.uncovered, x.longest]),
                        "floorKept": [fl.true_floor, fl.kept],
                        "earlyExit": fl.early_exit,
                        "lostS": v.identity_lost_s(),
                        "carerHolds": v.carer_holds(),
                        "carerHolder": v.carer_holder().map(|(i, k, h, p)| serde_json::json!([i, k, h.name(), p.name()])),
                        "figureChanges": v.figure_changes().iter().map(|x| serde_json::json!([x.track, x.born.name(), x.ambiguous, x.first, x.frames])).collect::<Vec<_>>(),
                        "acted": [a.refused, a.held, a.proxy, a.frames],
                        "falseOnsets": v.false_onsets(),
                        "falseAlarms": v.false_alarms(),
                    }))
                })
                .collect();
            visits_json.push(serde_json::json!({
                "visit": e.id,
                "draw": d.map(|d| serde_json::json!({ "resident": d.resident, "cell": GSet::F.cell_name(d.cell), "heldOut": d.held_out, "entryAfterFallS": d.entry_s, "carerBetween": d.between, "posture": d.posture.map(|p| format!("{p:?}")), "walker": d.walker })),
                "configs": per,
            }));
        }
    }
    if kind == Kind::GKneel {
        let _ = writeln!(md, "\nOver the kneel (the carer's true state Kneeling):\n\n| configuration | the role on: no one / resident-born / carer-born / phantom / unplaced (ambiguous), frames | the perceived state, frames |\n|---|---|---|");
        for (c, nm) in names.iter().enumerate() {
            let vs = gv[c].as_ref().ok_or("G-N: every configuration is replayed")?;
            let mut h = g::Holders::default();
            let mut states: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
            for v in vs {
                let kneel = v.kneel();
                let x = v.holders(&kneel);
                h.nobody += x.nobody;
                h.ambiguous += x.ambiguous;
                (0..4).for_each(|b| h.by[b] += x.by[b]);
                for &i in &kneel {
                    *states.entry(format!("{:?}", v.frames[i].state)).or_default() += 1;
                }
            }
            let _ = writeln!(md, "| {nm} | {} / {} / {} / {} / {} ({}) | {} |", h.nobody, h.by[0], h.by[1], h.by[2], h.by[3], h.ambiguous, states.iter().map(|(k, x)| format!("{k} {x}")).collect::<Vec<_>>().join(", "));
        }
        let _ = writeln!(md, "\nVisits with a false Fall, by frame (the care engine's Fall alarms / the tally's false falls):\n");
        for (c, nm) in names.iter().enumerate() {
            let vs = gv[c].as_ref().ok_or("G-N: every configuration is replayed")?;
            let list: Vec<String> = vs.iter().filter(|v| !v.false_alarms().is_empty() || !v.false_onsets().is_empty()).map(|v| format!("{} ({:?} / {:?})", v.id, v.false_alarms(), v.false_onsets())).collect();
            let _ = writeln!(md, "- **{nm}**: {}", if list.is_empty() { "none".into() } else { list.join("; ") });
        }
        for j in 0..n {
            let per: Vec<serde_json::Value> = names
                .iter()
                .enumerate()
                .filter_map(|(c, nm)| {
                    let v = &gv[c].as_ref()?[j];
                    let x = v.holders(&v.kneel());
                    let a = v.acted();
                    Some(serde_json::json!({ "config": nm, "falseAlarms": v.false_alarms(), "falseOnsets": v.false_onsets(), "kneelHolders": [x.nobody, x.by[0], x.by[1], x.by[2], x.by[3], x.ambiguous], "kneelStates": v.kneel().iter().map(|&i| format!("{:?}", v.frames[i].state)).collect::<Vec<_>>(), "acted": [a.refused, a.held, a.proxy, a.frames] }))
                })
                .collect();
            let cell = g::k_of(GSet::N, &id(j)).map(|k| GSet::N.cell_name(g::slot(k, g::GN_CELLS).1));
            visits_json.push(serde_json::json!({ "visit": id(j), "cell": cell, "configs": per }));
        }
    }
    let _ = writeln!(md, "\nEach configuration:\n");
    for (c, nm) in names.iter().enumerate() {
        let oracle = match (&r.oracle[c], &r.figures[c]) {
            (Some(_), _) => ", with G*'s truth oracle of each visit's births (`g::oracle_of`; its births the reference's and (H) 0, `g::gstar_holds`)",
            (None, Some((true, _))) => ", with the figure oracle set before every frame from its tracks by whom they are on by truth, a holder on the carer released (`g::figure_oracle`; its births and tracks the reference's, every rule's holder on her and no holder on the carer, `g::gfig_holds`)",
            (None, Some((false, _))) => ", with the figure oracle set before every frame from its tracks by whom they are on by truth, without its release (`g::figure_oracle`; its births and tracks the reference's and every rule's holder on her, `g::gfig_holds`)",
            (None, None) => "",
        };
        let _ = writeln!(md, "- **{nm}**: `{:?}`{oracle}", configs[c]);
    }
    let _ = writeln!(md);
    // This condition's part of P.4.
    let mut bars = Vec::new();
    let mut waits = Vec::new();
    if let Some(rc) = refc {
        for &(c, rule) in &cands {
            let mut b = Vec::new();
            match kind {
                Kind::GFall => {
                    let (rv, cv) = (gv[rc].as_ref().ok_or("G-F: the reference is replayed")?, gv[c].as_ref().ok_or("G-F: the candidate is replayed")?);
                    b = g::gf_bars(rv, cv)?;
                    if rule == "g0" {
                        waits.push((c, g::waits_for_m2(&b, rv, cv)));
                    }
                }
                Kind::LongStay | Kind::C2Stay => b.push(g::r_new("long stays, missed or late (as (I1))", &ids, &fails[rc], &fails[c])),
                Kind::Leaves => b.push(g::r_new("wrong hand-overs and premature exits (F3's failing leaves)", &ids, &fails[rc], &fails[c])),
                Kind::Episodes => {
                    let tallies = |x: usize| r.runs[x].episodes.iter().map(|er| er.tally.clone()).collect::<Vec<_>>();
                    b = g::e_lines(&tallies(rc), &tallies(c)).into_iter().map(|x| g::Bar { line: format!("{}: (e) {}", r.cond.condition, x.line), ..x }).collect();
                }
                Kind::Visit | Kind::PartELongStay | Kind::GKneel => {}
            }
            bars.push((c, b));
        }
    }
    // G-F: every visit failing a bar under a candidate, with its draw and both configurations' classes.
    if let (Kind::GFall, Some(rc)) = (kind, refc) {
        let _ = writeln!(md, "G-F visits failing a bar under a candidate (P.4), each with its draw and the classes under the reference and the candidate (each a dump to make):\n");
        for (c, b) in &bars {
            let failing: std::collections::BTreeSet<&String> = b.iter().filter(|x| !x.pass).flat_map(|x| &x.visits).collect();
            let _ = writeln!(md, "- **{}**: {}", names[*c], if failing.is_empty() { "none" } else { "" });
            let unlike: std::collections::BTreeMap<usize, usize> = first_unlike(r, *c, rc).into_iter().collect();
            for v in failing {
                let Some(j) = ids.iter().position(|x| x == v) else { continue };
                let bars_failed: Vec<&str> = b.iter().filter(|x| !x.pass && x.visits.contains(v)).map(|x| x.bar).collect();
                let (rv, cv) = (gv[rc].as_ref().map(|x| &x[j]), gv[*c].as_ref().map(|x| &x[j]));
                // G*: its oracle's tracks by truth, from the first frame unlike the reference to the frame deciding
                // the last bar failed (the ruling on G*'s row).
                let oracle = match (r.oracle[*c].is_some(), cv) {
                    (true, Some(x)) => {
                        let (from, to) = failing_span(x, unlike.get(&j).copied(), &bars_failed);
                        let tracks = g::oracle_figures(x, from, to);
                        failing_figures.push(serde_json::json!({ "config": names[*c], "visit": v, "bars": bars_failed, "from": from, "to": to, "crossed": tracks.iter().any(|t| t.crossed), "tracks": tracks.iter().map(|t| serde_json::json!([t.track, if t.barred { "barred" } else { "freed" }, t.born.name(), t.ambiguous, t.her, t.other, t.crossed])).collect::<Vec<_>>() }));
                        oracle_line(&tracks, from, to)
                    }
                    _ => String::new(),
                };
                let _ = writeln!(md, "  - {v} ({}) fails {}: {}: {}; {}: {}{oracle}", draws[j].map_or("-".into(), |d| draw_line(&d)), bars_failed.join(" "), names[rc], rv.map_or("-".into(), g_classes), names[*c], cv.map_or("-".into(), g_classes));
                // The ruling on the figure oracle's design: on every failing visit, the reference's holder on its
                // deciding frames by whom it is on (it does not gate), and the figure oracle's own frames.
                let (Some(rv), Some(cv)) = (rv, cv) else { continue };
                let (line, json, on_her) = reference_holders(rv, cv, &bars_failed);
                let _ = writeln!(md, "{line}");
                reference_holder_json.push(serde_json::json!({ "config": names[*c], "visit": v, "reference": json }));
                tally[*c][on_her.map_or(2, |x| usize::from(!x))] += 1;
                if r.figures[*c].is_some() {
                    let (from, to) = failing_span(cv, unlike.get(&j).copied(), &bars_failed);
                    let (line, json) = figure_line(cv, from, to, &bars_failed);
                    let _ = writeln!(md, "{line}");
                    figure_oracle_json.push(serde_json::json!({ "config": names[*c], "visit": v, "figureOracle": json }));
                }
            }
        }
        let _ = writeln!(md);
        let _ = writeln!(md, "The reference's holder on its deciding frames (the ruling on the figure oracle's design; it does not gate, and the bars stay as registered): on each visit above, the track holding the role under `{}` on the frames that decide each bar failed against it ((F) its perceived floor onset and first Fall alarm; (K) the candidate's early floor exit; (L) the candidate's identity-lost run; (H) none, as it does not compare with the reference), by whom it is on by truth on each (`g::Whom`: detected, placed and nearer her or the carer within 1.0 m, each track on its own; otherwise on no one). The failing visits with it on her on every such frame / not on her on some / with no such frame:\n", names[rc]);
        for (c, b) in &bars {
            if b.iter().any(|x| !x.pass) {
                let _ = writeln!(md, "- **{}**: {} / {} / {}", names[*c], tally[*c][0], tally[*c][1], tally[*c][2]);
            }
        }
        let _ = writeln!(md);
    }
    let json = serde_json::json!({ "set": r.cond.set, "condition": r.cond.condition, "commit": full, "dirty": dirty, "reference": ref_name, "g": rows, "hBreakdown": h_lines, "figureChanges": fig_lines, "failingFigures": failing_figures, "referenceHolders": reference_holder_json, "figureOracleFailing": figure_oracle_json, "visits": visits_json });
    Ok((md, json, GCond { ids, false_falls, bars, waits }))
}

/// The G development plan's P.4 on one set, over its conditions' parts (`GCond`): for each candidate against the
/// reference, (N) on every set but G-F (`g::n_bars`, every condition's visits together), then each condition's
/// bars ((F), (H), (K) and (L) on G-F; (R) where the set has it), whether all hold on this page, and on G-F
/// whether G0 waits for M2. A candidate passes P.4 only if it passes on every page, G-F, G-N and the 13
/// development replays, and check T.
fn g_set_bars(set: &str, names: &[String], conds: &[GCond]) -> (String, serde_json::Value) {
    let mut md = format!("## The G development plan's P.4 on {set}\n\n");
    let Some((rc, cands)) = g_candidates(names) else {
        let _ = writeln!(md, "P.4 needs the reference `{}` among the configurations: not computed.\n", vigil_perception_lab::configs::default_name().unwrap_or("(the shipped default has no name)"));
        return (md, serde_json::json!({ "set": set, "p4": null }));
    };
    if cands.is_empty() {
        let _ = writeln!(md, "No candidate (`{}+g0`, `{}+g1`) among the configurations: not computed.\n", names[rc], names[rc]);
        return (md, serde_json::json!({ "set": set, "p4": null }));
    }
    let ids: Vec<String> = conds.iter().flat_map(|x| x.ids.clone()).collect();
    let ff = |c: usize| conds.iter().flat_map(|x| x.false_falls[c].clone()).collect::<Vec<_>>();
    let _ = writeln!(md, "Each candidate against `{}`. A candidate passes P.4 only if it passes on every page (G-F: (F), (H), (K), (L); G-N and the 13 development replays: (N), and (R) where the set has it) and check T.\n\n| candidate | bar | holds | measured | failing visits |\n|---|---|---|---|---|", names[rc]);
    let mut p4 = Vec::new();
    for (c, rule) in cands {
        let mut bars = if set == g::GF_NAME { Vec::new() } else { g::n_bars(&ids, &ff(rc), &ff(c)) };
        bars.extend(conds.iter().flat_map(|x| x.bars.iter().filter(|b| b.0 == c).flat_map(|b| b.1.clone())));
        for b in &bars {
            let _ = writeln!(md, "| {} | {} | {} | {} | {} |", names[c], b.bar, if b.pass { "yes" } else { "no" }, b.line, b.visits.join(" "));
        }
        let waits = conds.iter().flat_map(|x| x.waits.iter().filter(|w| w.0 == c).map(|w| w.1)).next();
        p4.push(serde_json::json!({ "candidate": names[c], "rule": rule, "passes": g::passes(&bars), "waitsForM2": waits, "bars": bars.iter().map(|b| serde_json::json!({ "bar": b.bar, "pass": b.pass, "line": b.line, "visits": b.visits })).collect::<Vec<_>>() }));
        let _ = writeln!(
            md,
            "| {} | all on this page | {} | {} |  |",
            names[c],
            if g::passes(&bars) { "yes" } else { "no" },
            waits.map_or(String::new(), |w| format!("G0 waits for M2 (fails only (F), each such visit with no track on her from the true fall to the reference's Fall): {}", if w { "yes" } else { "no" })),
        );
    }
    let _ = writeln!(md);
    (md, serde_json::json!({ "set": set, "reference": names[rc], "p4": p4 }))
}

pub(super) fn replay_report(lab: &Lab, a: &Args, name: &str) -> Result<(), String> {
    let [model] = &a.models[..] else { return Err("--n44-dev-replay --models M: one model".into()) };
    let h = part_e::stature(a)?;
    let names = a.n44_dev_configs.clone().ok_or("--n44-dev-replay needs --n44-dev-configs A,B,..")?;
    let (configs, oracle): (Vec<PerceptionConfig>, Vec<Option<Oracle>>) = names.iter().map(|n| replay_config(n, h)).collect::<Result<Vec<_>, _>>()?.into_iter().unzip();
    // The dumps and frame digests replay a visit without an oracle.
    if oracle.iter().any(Option::is_some) && (a.n44_dev_dump || a.n44_dev_frames.is_some()) {
        return Err(format!("--n44-dev-configs with G* (+{}) or the figure oracle (+{}, +{}): not with --n44-dev-dump or --n44-dev-frames", g::GSTAR, g::GFIG, g::GFIG_NORELEASE));
    }
    let done = replay(lab, a, name, &configs, &oracle, model)?;
    let scene = EpisodeScene::new(lab, model)?;
    let mut md = format!("# N-44 development replay: {name}\n\nDevelopment data; scores nothing registered. Model {} ({}). Configurations: {}. The first is the reference for new failures.\n\n", model.display(), file_sha256(model), names.join(", "));
    let mut body = Vec::new();
    // The G development plan's P.3 and P.4: on G-F and G-N, and on any set replayed with its candidates.
    let g_cands = g_candidates(&names);
    let g_on = done.iter().any(|r| matches!(r.cond.kind, Kind::GFall | Kind::GKneel)) || g_cands.as_ref().is_some_and(|x| !x.1.is_empty());
    let mut g_conds = Vec::new();
    for r in &done {
        let _ = writeln!(md, "## {} {} ({} visits)\n", r.cond.set, r.cond.condition, r.ks.len());
        let mut fails: Vec<Vec<bool>> = Vec::new();
        let mut lines: Vec<Vec<String>> = Vec::new();
        let mut marks: Vec<Vec<Vec<usize>>> = Vec::new();
        let door = |p: [f32; 2]| scene.room.dist_to_bathroom_door(p);
        for (run, cfg) in r.runs.iter().zip(&configs) {
            let (mut f, mut l, mut m) = (Vec::new(), Vec::new(), Vec::new());
            for (j, er) in run.episodes.iter().enumerate() {
                let (bad, what, at) = judge(r.cond.kind, &r.cond.episodes[r.ks[j]], er, &door, cfg.state.bathroom_door_m)?;
                f.push(bad);
                l.push(what);
                m.push(at);
            }
            fails.push(f);
            lines.push(l);
            marks.push(m);
        }
        let _ = writeln!(md, "| configuration | failing visits | new against {} | fixed against {} | visits / frames unlike {} | tally |\n|---|---|---|---|---|---|", names[0], names[0], names[0]);
        for (c, n) in names.iter().enumerate() {
            let ids = |pick: &dyn Fn(usize) -> bool| -> Vec<String> { (0..r.ks.len()).filter(|&j| pick(j)).map(|j| r.cond.episodes[r.ks[j]].id.clone()).collect() };
            let failing = ids(&|j| fails[c][j]);
            let new = ids(&|j| fails[c][j] && !fails[0][j]);
            let fixed = ids(&|j| !fails[c][j] && fails[0][j]);
            let t = &r.runs[c].tally;
            // The returns: the care engine's first leave of InBathroom at or after the true exit.
            let returns = || -> Result<String, String> {
                let (mut within, mut by5, mut later, mut never, mut not_hers, mut max) = (0, 0, 0, 0, 0, 0f32);
                for (j, er) in r.runs[c].episodes.iter().enumerate() {
                    let e = &r.cond.episodes[r.ks[j]];
                    let t: Vec<f32> = e.frames.iter().map(|f| f.t).collect();
                    match return_after(&t, er, &door_leaf::resident_gaps(e, &er.seen())?) {
                        None => never += 1,
                        Some((dt, ok)) => {
                            max = max.max(dt);
                            not_hers += usize::from(!ok);
                            if dt <= door_leaf::return_window_s() {
                                within += 1;
                            } else if dt <= 5.0 {
                                by5 += 1;
                            } else {
                                later += 1;
                            }
                        }
                    }
                }
                Ok(format!("returns within {:.1} s {within}, by 5 s {by5}, later {later}, none {never}, max {max:.1} s, identity not hers {not_hers}", door_leaf::return_window_s()))
            };
            let extra = match r.cond.kind {
                Kind::Leaves => {
                    let mut s = leaf_retrain::Leaves::default();
                    for (j, er) in r.runs[c].episodes.iter().enumerate() {
                        s.add(&leaf_retrain::leaves(&r.cond.episodes[r.ks[j]], &er.truth, &er.confirmed, &er.seen())?);
                    }
                    format!("leaves {} wrong {} premature {}; {}", s.leaves, s.wrong, s.premature, returns()?)
                }
                Kind::LongStay | Kind::Visit | Kind::PartELongStay | Kind::C2Stay => returns()?,
                Kind::Episodes => {
                    let onsets: usize = r.runs[c].episodes.iter().map(|er| (1..er.confirmed.len()).filter(|&i| inside(&er.confirmed[i]) && !inside(&er.confirmed[i - 1])).count()).sum();
                    let longs: usize = r.runs[c].episodes.iter().map(|er| part_e2::long_stay_frames(er).len()).sum();
                    format!("falls {}/{} false falls {} exits {}/{} false exits {} false without aid {} agree {}/{} onsets {onsets} long stays {longs}", t.falls_detected, t.falls, t.false_falls, t.exits_detected, t.true_exits, t.false_exits, t.false_without_aid, t.agree, t.frames)
                }
                Kind::GFall | Kind::GKneel => {
                    let care: usize = r.runs[c].episodes.iter().enumerate().map(|(j, er)| care_false(&r.cond.episodes[r.ks[j]], er)).sum();
                    format!("falls {}/{} false falls {} care Fall alarms with no fall {care}", t.falls_detected, t.falls, t.false_falls)
                }
            };
            let (mut vd, mut fd) = (0usize, 0usize);
            for (x, y) in r.runs[c].episodes.iter().zip(&r.runs[0].episodes) {
                let n = (0..x.states.len()).filter(|&i| x.states[i] != y.states[i] || x.confirmed[i] != y.confirmed[i] || x.people[i] != y.people[i]).count();
                vd += usize::from(n > 0);
                fd += n;
            }
            let _ = writeln!(md, "| {n} | {} {} | {} | {} | {vd} / {fd} | {extra} |", failing.len(), failing.join(" "), new.join(" "), fixed.join(" "));
            body.push(serde_json::json!({ "set": r.cond.set, "condition": r.cond.condition, "config": n, "failing": failing, "new": new, "fixed": fixed, "extra": extra }));
        }
        let _ = writeln!(md);
        if r.cond.kind == Kind::C2Stay {
            let (s, j) = c2_section(lab, &scene, r, &names, &configs)?;
            md += &s;
            body.push(j);
        }
        if g_on {
            let (s, j, part) = g_section(lab, &scene, r, &names, &configs, &fails)?;
            md += &s;
            body.push(j);
            g_conds.push(part);
        }
        for (j, &k) in r.ks.iter().enumerate() {
            let any = (0..names.len()).any(|c| fails[c][j]);
            let named = a.n44_dev_visits.as_ref().is_some_and(|v| v.contains(&r.cond.episodes[k].id));
            if !any && !named {
                continue;
            }
            let _ = writeln!(md, "### {}\n", r.cond.episodes[k].id);
            for (c, n) in names.iter().enumerate() {
                let _ = writeln!(md, "- {n}: {}{}", if fails[c][j] { "FAIL " } else { "" }, lines[c][j]);
            }
            if named && a.n44_dev_dump {
                let at: Vec<usize> = marks.iter().flat_map(|m| m[j].iter().copied()).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
                // C2-F (the plan's P.3 and note 4, N4.3): each marked frame its own dump under every
                // configuration, named by the configurations that mark it; other sets one dump around all.
                // With the G plan's candidates (its P.3's dumps): for each candidate unlike the reference on
                // the visit, its first frame unlike it, under the reference and the candidate.
                let all: Vec<usize> = (0..names.len()).collect();
                let g_windows: Vec<(Vec<usize>, String, Vec<usize>)> = match (&g_cands, g_on) {
                    (Some((rc, cands)), true) => cands
                        .iter()
                        .filter_map(|&(c, _)| first_unlike(r, c, *rc).into_iter().find(|x| x.0 == j).map(|(_, f)| (vec![f], format!(" (the first frame unlike {} under {})", names[*rc], names[c]), vec![*rc, c])))
                        .collect(),
                    _ => Vec::new(),
                };
                let windows: Vec<(Vec<usize>, String, Vec<usize>)> = if !g_windows.is_empty() {
                    g_windows
                } else if r.cond.kind == Kind::C2Stay {
                    at.iter().map(|&f| (vec![f], format!(" (marked under {})", names.iter().zip(&marks).filter(|(_, m)| m[j].contains(&f)).map(|(n, _)| n.as_str()).collect::<Vec<_>>().join(", ")), all.clone())).collect()
                } else {
                    vec![(at, String::new(), all.clone())]
                };
                for (w, whose, under) in &windows {
                    for (c, n) in names.iter().enumerate().filter(|(c, _)| under.contains(c)) {
                        let (ci, v) = r.var[c];
                        let _ = writeln!(md, "\n{n}, frames around {w:?}{whose}:\n\n```text\n{}```", dump(lab, &scene, &r.cond.episodes[k], &r.frames[ci][j], r.fits[j].as_deref(), configs[c], v, w, a.n44_dev_before, a.n44_dev_after)?);
                    }
                }
            }
            let _ = writeln!(md);
        }
    }
    if g_on {
        let (s, j) = g_set_bars(name, &names, &g_conds);
        md += &s;
        body.push(j);
    }
    if let Some(path) = &a.n44_dev_frames {
        let _ = writeln!(md, "## Frame digests (`--n44-dev-frames`)\n\n| configuration | frames | unlike {} | sha256 of its lines |\n|---|---|---|---|", names[0]);
        for (n, (frames, unlike, sha)) in names.iter().zip(frame_digests(lab, &scene, &done, &configs, &names, path)?) {
            let _ = writeln!(md, "| {n} | {frames} | {unlike} | {sha} |");
        }
        let _ = writeln!(md);
    }
    write_page(a, &md, &serde_json::json!({ "development": "N-44 development replay; scores nothing registered", "set": name, "configs": names, "rows": body }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A cache opens with this commit's scripts, or with them in every
    /// column but the layout digest (B48's notch wall); a visit, frame count,
    /// truth or variation that differs, or another visit list, is refused.
    #[test]
    fn a_cache_opens_only_if_its_visits_are_this_commits_but_for_the_layout_digest() {
        let line = |layout: &str, frames: &str| format!("e2c00\tbathroom-visit\t1455\tlabels aa\tframes {frames}\tlayout {layout}\tvariation cc\n");
        let built = line("new", "bb") + &line("new", "dd");
        assert_eq!(scripts_match(&built, &built), Ok(false));
        assert_eq!(scripts_match(&(line("old", "bb") + &line("old", "dd")), &built), Ok(true));
        assert!(scripts_match(&(line("old", "bb") + &line("old", "xx")), &built).is_err(), "the truth differs");
        assert!(scripts_match(&line("new", "bb"), &built).is_err(), "a visit fewer");
    }

    /// The references are the configurations the registrations name: P0,
    /// P1′ and the cell; the shipped default is `cell+p` (Part E5's R+P);
    /// an unknown name is refused.
    #[test]
    fn the_reference_configurations_are_the_registered_ones() {
        let h = vigil_perception::POPULATION_STATURE_M.unwrap();
        assert_eq!(dev_config("p0", h).unwrap(), PerceptionConfig::p0());
        assert_eq!(dev_config("p1prime", h).unwrap(), vigil_perception::n44_fix(h));
        assert_eq!(dev_config("cell", h).unwrap(), part_e2::cell(h));
        assert_eq!(dev_config("cell+p", h).unwrap(), PerceptionConfig::default());
        assert_eq!(dev_config("c1", h).unwrap(), vigil_perception::companion_fix(h));
        assert_eq!(dev_config("comp:1/0.5/2/0.3/5/2", h).unwrap(), vigil_perception::companion_fix(h), "C1 is the companion rule at its values");
        assert!(dev_config("no such", h).is_err());
    }

    /// The C2 development plan's configurations by name: each candidate
    /// `c1+a1` .. `c1+b4` is C1 with its rule (`c2::with_rule`), A2 is
    /// `c1+p`, and the configs module's names are its configurations, the
    /// shipped default's name (note 1) among them. Another modifier is
    /// refused, naming the rules.
    #[test]
    fn the_c2_plans_configurations_have_their_names() {
        let h = vigil_perception::POPULATION_STATURE_M.unwrap();
        let c1 = vigil_perception::companion_fix(h);
        for r in c2::RULES {
            assert_eq!(dev_config(&format!("c1+{r}"), h).unwrap(), c2::with_rule(c1, r).unwrap(), "{r}");
        }
        assert_eq!(dev_config("c1+p", h).unwrap(), PerceptionConfig { joint_check_m: 1.0, ..c1 }, "A2: C1 with E5's P");
        let default = vigil_perception_lab::configs::default_name().expect("the default has a name");
        assert_eq!(dev_config(default, h).unwrap(), PerceptionConfig::default());
        for n in vigil_perception_lab::configs::NAMES {
            assert_eq!(dev_config(n, h).ok(), vigil_perception_lab::configs::by_name(n), "{n}");
        }
        let e = dev_config("c1+b5", h).unwrap_err();
        assert!(e.contains("a1, b1, b2, b3, b4"), "{e}");
    }

    /// The G development plan's candidates are the shipped default with its guard (`placement+g0`, `+g1`), and
    /// P.4 finds them and its reference by name; G-F and G-N are development sets.
    #[test]
    fn the_g_plans_configurations_have_their_names() {
        let h = vigil_perception::POPULATION_STATURE_M.unwrap();
        let base = PerceptionConfig::default();
        for r in g::RULES {
            assert_eq!(dev_config(&format!("placement+{r}"), h).unwrap(), g::with_rule(base, r).unwrap(), "{r}");
        }
        let e = dev_config("placement+g2", h).unwrap_err();
        assert!(e.contains("g0, g1"), "{e}");
        let names: Vec<String> = ["placement", "cell", "placement+g0", "placement+g1", "cell+g0"].map(String::from).to_vec();
        assert_eq!(g_candidates(&names), Some((0, vec![(2, "g0"), (3, "g1")])), "cell+g0 is not a candidate");
        assert_eq!(g_candidates(&names[1..]), None, "no reference");
        assert!(SETS.contains(&g::GF_NAME) && SETS.contains(&g::GN_NAME));
    }

    /// G* (`placement+gstar`) is G1's configuration with the truth oracle, which only the replay sets: every
    /// other tool refuses the name, the replay's own configurations mark it alone, and P.4 scores it as it scores
    /// a candidate.
    #[test]
    fn g_star_is_g1_with_the_oracle_and_only_the_replay_runs_it() {
        let h = vigil_perception::POPULATION_STATURE_M.unwrap();
        let g1 = g::with_rule(PerceptionConfig::default(), "g1").unwrap();
        let e = dev_config("placement+gstar", h).unwrap_err();
        assert!(e.contains("only in --n44-dev-replay"), "{e}");
        assert_eq!(replay_config("placement+gstar", h), Ok((g1, Some(Oracle::Births))));
        assert_eq!(replay_config("placement+g1", h), Ok((g1, None)));
        assert_eq!(replay_config("placement", h), Ok((PerceptionConfig::default(), None)));
        assert!(replay_config("gstar", h).is_err() && replay_config("placementgstar", h).is_err());
        let names: Vec<String> = ["placement", "placement+g1", "placement+gstar"].map(String::from).to_vec();
        assert_eq!(g_candidates(&names), Some((0, vec![(1, "g1"), (2, g::GSTAR)])));
    }

    /// The figure oracle (`placement+gfig`, and `placement+gfig-norelease` without its release) is G1's
    /// configuration with the per-frame oracle, which only the replay sets: every other tool refuses both names,
    /// the replay's configurations mark each with its release, and P.4 scores both as it scores a candidate.
    #[test]
    fn the_figure_oracle_is_g1_with_its_per_frame_oracle_and_only_the_replay_runs_it() {
        let h = vigil_perception::POPULATION_STATURE_M.unwrap();
        let g1 = g::with_rule(PerceptionConfig::default(), "g1").unwrap();
        for n in ["placement+gfig", "placement+gfig-norelease"] {
            let e = dev_config(n, h).unwrap_err();
            assert!(e.contains("the figure oracle runs only in --n44-dev-replay"), "{e}");
        }
        assert_eq!(replay_config("placement+gfig", h), Ok((g1, Some(Oracle::Figures { release: true }))));
        assert_eq!(replay_config("placement+gfig-norelease", h), Ok((g1, Some(Oracle::Figures { release: false }))));
        assert!(replay_config("gfig", h).is_err() && replay_config("placement+gfig-release", h).is_err() && replay_config("placementgfig", h).is_err());
        let names: Vec<String> = ["placement", "placement+gstar", "placement+gfig", "placement+gfig-norelease", "cell+gfig"].map(String::from).to_vec();
        assert_eq!(g_candidates(&names), Some((0, vec![(1, g::GSTAR), (2, g::GFIG), (3, g::GFIG_NORELEASE)])), "cell+gfig is not one");
    }

    /// On a failing visit, the reference's holder on its deciding frames by whom it is on, per bar failed (each
    /// bar once; (H) has none), and whether it is on her on all of them; the figure oracle's own frames from the
    /// divergence to the decision, with her tracks, its holder and each bar's deciding frame.
    #[test]
    fn a_failing_visit_reads_the_references_holder_on_its_deciding_frames_and_the_figure_oracles_frames() {
        use g::{TrackOn, Whom};
        use vigil_core::state::PersonState::{LyingOnFloor, Standing};
        let visit = |state: &dyn Fn(usize, PersonState) -> PersonState, role: &dyn Fn(usize) -> Option<u32>| {
            let frames = (0..300)
                .map(|i| {
                    let s = if (50..250).contains(&i) { LyingOnFloor } else { Standing };
                    g::GFrame {
                        t: i as f32 / 5.0,
                        her: Some(([2.0, 2.0], s)),
                        carer: Some(([2.6, 2.0], Standing)),
                        state: state(i, s),
                        confirmed: Some(s),
                        role: role(i),
                        her_paired: true,
                        rule: vigil_perception::IdentityRule::Kept,
                        acts: vigil_perception::FloorGuardActs::default(),
                        fall_alarms: usize::from(i == 53),
                    }
                })
                .collect::<Vec<_>>();
            let on = |track, whom| TrackOn { track, detected: true, at: Some([2.0, 2.0]), whom };
            let tracks = (0..300).map(|i| if (90..110).contains(&i) { vec![on(1, Whom::NoOne), on(2, Whom::Carer)] } else { vec![on(1, Whom::Her), on(2, Whom::Carer)] }).collect();
            g::GVisit::new("v".into(), Some(10.0), frames, vec![]).with_figures(vec![vec![]; 300]).unwrap().with_tracks(tracks).unwrap()
        };
        let reference = visit(&|_, s| s, &|i| Some(if (95..105).contains(&i) { 2 } else { 1 }));
        let candidate = visit(&|i, s| if (100..250).contains(&i) { Standing } else { s }, &|i| (!(60..120).contains(&i)).then_some(1));
        let (line, json, on_her) = reference_holders(&reference, &candidate, &["(F)", "(F)", "(H)", "(K)", "(L)"]);
        assert_eq!(
            line,
            "    - the reference's holder on its deciding frames, by truth (it does not gate): (F) frames 50, 53: on her 2, on the carer 0, on no one 0, no holder 0; (H) none; (K) frame 100: on her 0, on the carer 1, on no one 0, no holder 0; (L) frames 60 to 119 (60): on her 40, on the carer 10, on no one 10, no holder 0; on her on every one: no"
        );
        assert_eq!((on_her, json["onHer"].clone()), (Some(false), serde_json::json!(false)));
        assert_eq!(reference_holders(&reference, &candidate, &["(F)"]).2, Some(true));
        assert_eq!(reference_holders(&reference, &candidate, &["(H)"]).2, None, "no deciding frame");
        let (line, json) = figure_line(&candidate, 60, 119, &["(K)", "(L)", "(L)"]);
        assert_eq!(line, "    - the figure oracle, frames 60 to 119: a track on her on 40 of 60; its holder on her 0, on the carer 0, on no one 0, no holder 60; deciding (K) frame 100, (L) frame 119");
        assert_eq!(json["herTracked"], 40);
        assert!(figure_line(&candidate, 290, 400, &["(H)"]).0.starts_with("    - the figure oracle, frames 290 to 400: a track on her on 10 of 10;"), "to the visit's last frame");
        assert_eq!([frames_named(&[]), frames_named(&[4]), frames_named(&[4, 9]), frames_named(&[4, 5, 6])], ["no frame", "frame 4", "frames 4, 9", "frames 4 to 6 (3)"]);
    }

    /// G*'s failing lines read its oracle's tracks from the first frame unlike the reference to the latest frame
    /// deciding a failed bar ((K) its early exit, (L) the end of its identity-lost run), and say whether one of them
    /// is on the other person than its birth names.
    #[test]
    fn g_stars_failing_lines_read_its_oracle_tracks_from_the_divergence_to_the_decision() {
        use vigil_core::state::PersonState::{LyingOnFloor, Standing};
        let frames = (0..300)
            .map(|i| {
                let s = if (50..250).contains(&i) { LyingOnFloor } else { Standing };
                g::GFrame {
                    t: i as f32 / 5.0,
                    her: Some(([2.0, 2.0], s)),
                    carer: Some(([2.6, 2.0], Standing)),
                    state: if (100..250).contains(&i) { Standing } else { s },
                    confirmed: Some(s),
                    role: (!(60..120).contains(&i)).then_some(1),
                    her_paired: true,
                    rule: vigil_perception::IdentityRule::Kept,
                    acts: vigil_perception::FloorGuardActs::default(),
                    fall_alarms: 0,
                }
            })
            .collect();
        let v = g::GVisit::new("v".into(), Some(10.0), frames, vec![]);
        assert_eq!((v.decides("(K)"), v.decides("(L)")), (Some(100), Some(119)));
        assert_eq!(failing_span(&v, Some(80), &["(K)", "(L)"]), (80, 119));
        assert_eq!(failing_span(&v, None, &["(K)"]), (0, 100));
        assert_eq!(failing_span(&v, Some(130), &["(K)", "(H)"]), (130, 130), "never before the divergence");
        let t = |track, barred, born, her, other, crossed| g::OracleFigure { track, barred, born, ambiguous: false, her, other, crossed };
        let line = oracle_line(&[t(1, false, g::Born::Resident, 20, 0, false), t(2, true, g::Born::Carer, 10, 10, true)], 80, 119);
        assert_eq!(line, "; G*'s oracle tracks by truth, frames 80 to 119: #1 freed resident-born: on her 20, on another person 0, #2 barred carer-born: on her 10, on another person 10; one on the other person than its birth names: yes");
        assert!(oracle_line(&[t(1, false, g::Born::Resident, 20, 0, false)], 0, 9).ends_with("on another person 0; one on the other person than its birth names: no"));
        assert!(oracle_line(&[], 0, 9).contains("frames 0 to 9: none;"));
    }

    use vigil_perception::Placement;

    /// A configuration runs from the detections only with one of their two
    /// placements (P0's, the cell's) and a decoding a cache holds (the shipped
    /// one, or exclusive keypoint peaks).
    #[test]
    fn a_configuration_needs_a_cached_placement() {
        let h = vigil_perception::POPULATION_STATURE_M.unwrap();
        assert_eq!(variant_of(&PerceptionConfig::p0(), h), Ok(0));
        assert_eq!(variant_of(&PerceptionConfig::default(), h), Ok(1));
        let other = PerceptionConfig { placement: Placement::Upright { stature_m: 1.7 }, ..PerceptionConfig::default() };
        assert!(variant_of(&other, h).is_err());
        let joints = PerceptionConfig { placement: Placement::Joints, ..PerceptionConfig::p0() };
        assert!(variant_of(&joints, h).is_err());
        let mut decode = PerceptionConfig::default();
        decode.decode.split_family_share = 2.0;
        assert!(variant_of(&decode, h).is_err());
        assert_eq!(variant_of(&dev_config("cell+k", h).unwrap(), h), Ok(1), "exclusive peaks: its own cache, the same placements");
        assert_eq!(variant_of(&dev_config("p0+k", h).unwrap(), h), Ok(0));
    }

    /// `+k` is the named configuration with exclusive keypoint peaks and
    /// nothing else changed; without it, the shipped decoding.
    #[test]
    fn a_plus_k_name_is_its_configuration_with_exclusive_peaks() {
        let h = vigil_perception::POPULATION_STATURE_M.unwrap();
        for n in ["p0", "cell", "c1", "comp:1/0.5/2/0.3/5/2"] {
            let (off, on) = (dev_config(n, h).unwrap(), dev_config(&format!("{n}+k"), h).unwrap());
            assert!(!off.decode.exclusive_keypoints && on.decode.exclusive_keypoints, "{n}");
            assert_eq!(PerceptionConfig { decode: off.decode, ..on }, off, "{n}: only the decoding differs");
        }
        assert!(dev_config("no such+k", h).is_err());
    }

    /// The comparisons of a condition's visits add up field by field.
    #[test]
    fn comparisons_add_up() {
        let one = Compared { frames_run: 10, by_people: [3, 5, 2], identical: [3, 5, 1], as_cached: 10, ..Compared::default() };
        let mut sum = Compared::default();
        sum.add(&one);
        sum.add(&one);
        assert_eq!((sum.frames_run, sum.by_people, sum.identical, sum.as_cached), (20, [6, 10, 4], [6, 10, 2], 20));
    }

    /// `--n44-dev-frames`' digest is the frame's whole output: the same
    /// output gives the same digest, and the walker one ulp elsewhere, its
    /// bound gone, the person's role, the aid's distance or the confirmed
    /// state each give another.
    #[test]
    fn a_frame_digest_changes_with_any_output() {
        use vigil_contract::{PerceivedObject, PerceivedPerson, PerceptionFrame};
        let person = PerceivedPerson {
            track_id: 4,
            role: vigil_core::state::Role::Resident,
            bbox_px: [10.0, 20.0, 30.0, 60.0],
            area_px: 400,
            keypoints: vec![[15.0, 25.0, 0.9]],
            posture: PerceivedPosture::Walking,
            posture_confidence: 0.8,
            position: Some([2.0, 1.5]),
            with_aid: true,
        };
        let walker = PerceivedObject { bbox_px: [32.0, 30.0, 40.0, 62.0], area_px: 96, position: Some([2.3, 1.4]), position_error_m: Some(0.06) };
        let pf = PerceptionFrame { t: 3.2, people: vec![person.clone()], walker: Some(walker.clone()), robot: None, resident_state: PersonState::WalkingWithAid, resident_confidence: 0.8, truth_state: None };
        let aid = (Some(1.2), Some(0.06));
        let base = frame_digest(&pf, aid, Some(PersonState::WalkingWithAid), &[]);
        assert_eq!(base, frame_digest(&pf.clone(), aid, Some(PersonState::WalkingWithAid), &[]));
        let ulp = PerceivedObject { position: Some([f32::from_bits(2.3f32.to_bits() + 1), 1.4]), ..walker.clone() };
        let unbound = PerceivedObject { position_error_m: None, ..walker };
        let staff = PerceivedPerson { role: vigil_core::state::Role::Staff, ..person };
        let others = [
            frame_digest(&PerceptionFrame { walker: Some(ulp), ..pf.clone() }, aid, Some(PersonState::WalkingWithAid), &[]),
            frame_digest(&PerceptionFrame { walker: Some(unbound), ..pf.clone() }, aid, Some(PersonState::WalkingWithAid), &[]),
            frame_digest(&PerceptionFrame { people: vec![staff], ..pf.clone() }, aid, Some(PersonState::WalkingWithAid), &[]),
            frame_digest(&pf, (Some(1.25), Some(0.06)), Some(PersonState::WalkingWithAid), &[]),
            frame_digest(&pf, aid, Some(PersonState::Walking), &[]),
        ];
        for (k, d) in others.iter().enumerate() {
            assert_ne!(*d, base, "change {k}");
        }
    }
}
