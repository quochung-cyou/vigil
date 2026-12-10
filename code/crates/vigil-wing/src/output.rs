//! Writing a home run: the file names (one place), the sha256 of each JSON,
//! the plain JSON the tools read (stream renderer, QNX HIL, the day) and the
//! gzip copy the website serves.
//!
//! Why gzip on the site: one night is eight apartments at 10 Hz, about 60 MB
//! of JSON, while a CLI deployment on Vercel's Hobby plan may upload at most
//! 100 MB of files in total (vercel.com/docs/limits, "Static file uploads").
//! JSON compresses about tenfold; the browser inflates it with the standard
//! DecompressionStream. The gzip is deterministic (no name, mtime 0), so the
//! same run gives the same bytes, and every sha256 here is of the JSON
//! itself, so it identifies the content however it is stored.
//!
//! An apartment's recording is the one file per run and apartment that every
//! page plays. On the site it is the keyframed reduction of the full
//! recording (`site_recording`, vigil-day's KeyframeEncoder, LiDAR scans
//! kept): the web's frame blend replays every full frame within the stated
//! tolerances. The run folder keeps the full recording for the tools. The
//! wing names the site copy's sha256; the manifests record both, and the
//! tolerances.
//!
//! The one measurement a run makes of its host, how long the room node's
//! perception took per frame, is written apart, beside the apartment's
//! perception (`perception_timing_file`), so every other file of a run is
//! the same bytes on every run of the same inputs
//! (tests/reproducible_outputs.rs).
//!
//! A commissioning run (`vigil_wing_record --commissioning`) lists its
//! uncalibrated aid places in every manifest entry of its run folder, and
//! never reaches a site folder: `write_run` and `update_manifest`, which
//! write every site copy and site entry, refuse it (vigil-contract
//! `commissioning_refusal`).
//!
//! Every entry carries the run's stamp (ledger N-29 (3), `Provenance`): the
//! commit its code is at, or for a draft run (`--draft`) `"draft": true` and
//! no commit. A draft never reaches a site folder either: the recorder
//! refuses `--draft --site-dir` before anything runs, and `update_manifest`
//! refuses its site entries (vigil-contract `publish_refusal_for`).

use crate::sim::{apartment_recording_id, HomeRun};
use vigil_contract::{
    DesignValue, PerceivedObject, PerceptionRecording, ProvenanceKind, Recording, Reduction, SiteFileEntry,
};
use vigil_day::keyframes::{KeyframeEncoder, Tolerances};
use flate2::write::GzEncoder;
use flate2::{Compression, GzBuilder};
use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::{Path, PathBuf};

/// Folder of the recordings under the site root (web/public).
pub const SITE_RECORDINGS: &str = "recordings";

/// JSON file name of the wing's overview of run `run_id`.
pub fn wing_file(run_id: &str) -> String {
    format!("{run_id}.json")
}

/// JSON file name of an apartment's recording.
pub fn apartment_file(run_id: &str, apartment_id: &str) -> String {
    format!("{}.json", apartment_recording_id(run_id, apartment_id))
}

/// JSON file name of the camera perception beside a recording (the
/// website's convention: `<recording id>_perception.json`).
pub fn perception_file(recording_id: &str) -> String {
    format!("{recording_id}_perception.json")
}

/// JSON file name of the measured timing of that perception, frame for
/// frame (`PerceptionTiming`): wall-clock time, so outside the perception
/// file, which is the same bytes on every run of the same inputs.
pub fn perception_timing_file(recording_id: &str) -> String {
    format!("{recording_id}_perception_timing.json")
}

/// The timing file beside a perception file at any path, by the same rule:
/// `X.json` → `X_timing.json` (`X_perception.json` → `X_perception_timing.json`).
pub fn timing_beside(perception: &Path) -> PathBuf {
    let name = perception.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let stem = name.strip_suffix(".json").unwrap_or(&name);
    perception.with_file_name(format!("{stem}_timing.json"))
}

/// JSON file name of a run's night logs (`HomeNightLog`).
pub fn log_file(run_id: &str) -> String {
    format!("{run_id}_log.json")
}

/// The site path of a file the website serves gzipped.
pub fn site_path(file: &str) -> String {
    format!("{SITE_RECORDINGS}/{file}.gz")
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Deterministic gzip of `bytes` (best compression, no file name, mtime 0).
pub fn gzip(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut enc: GzEncoder<Vec<u8>> = GzBuilder::new().mtime(0).write(Vec::new(), Compression::best());
    enc.write_all(bytes).map_err(|e| format!("gzip: {e}"))?;
    enc.finish().map_err(|e| format!("gzip: {e}"))
}

/// The JSON inside a gzip file.
pub fn gunzip(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    std::io::copy(&mut flate2::read::GzDecoder::new(bytes), &mut out).map_err(|e| format!("gunzip: {e}"))?;
    Ok(out)
}

/// One file written.
#[derive(Clone, Debug)]
pub struct Written {
    pub file: String,
    /// sha256 of the JSON in the run folder.
    pub sha256: String,
    pub json_bytes: usize,
    /// Size of the gzip copy on the site, if one was written.
    pub site_bytes: Option<usize>,
    /// For an apartment recording, the site copy is its keyframed reduction
    /// (`site_recording`): the sha256 of that JSON and the tolerances it
    /// keeps. None: the site copy is the run folder's JSON itself.
    pub site: Option<SiteCopy>,
}

/// An apartment recording's site copy.
#[derive(Clone, Debug)]
pub struct SiteCopy {
    pub sha256: String,
    pub json_bytes: usize,
    /// How it was made from the run folder's JSON.
    pub method: &'static str,
    pub frames: usize,
    pub source_frames: usize,
    /// (name, value, unit) of every keyframe tolerance or quantisation step.
    pub steps: Vec<(&'static str, f64, &'static str)>,
}

/// `SiteCopy::method` of an apartment recording's site copy.
pub const KEYFRAMED: &str = "keyframes: vigil_day::keyframes::KeyframeEncoder, keeping LiDAR scans";
/// `SiteCopy::method` of a perception site copy.
pub const QUANTISED: &str = "quantised: output::site_perception";

/// Quantisation of the perception site copy [D], each below what the web
/// draws: 0.1 px on the 320 × 180 camera image, 1 cm on the floor plan,
/// 0.01 of a confidence. (name, step, unit) for the manifest.
pub const PERCEPTION_STEPS: [(&str, f32, &str); 3] = [("image", 0.1, "px"), ("floor", 0.01, "m"), ("confidence", 0.01, "1")];

/// `v` to a multiple of `step` (dividing, so the f32 printed is the decimal one).
fn quantise(v: f32, step: f32) -> f32 {
    let inv = (1.0 / step).round();
    (v * inv).round() / inv
}

/// The site copy of an apartment's camera perception: every field the
/// product recorded, quantised to `PERCEPTION_STEPS` (the JSON's digits are
/// most of its size). The schema is unchanged, so every reader reads it.
pub fn site_perception(p: &PerceptionRecording) -> PerceptionRecording {
    let [(_, px, _), (_, m, _), (_, conf, _)] = PERCEPTION_STEPS;
    let bbox = |b: [f32; 4]| b.map(|v| quantise(v, px));
    let pos = |p: Option<[f32; 2]>| p.map(|xy| xy.map(|v| quantise(v, m)));
    let object = |o: &PerceivedObject| PerceivedObject { bbox_px: bbox(o.bbox_px), area_px: o.area_px, position: pos(o.position), position_error_m: o.position_error_m };
    let mut site = p.clone();
    for f in &mut site.frames {
        f.resident_confidence = quantise(f.resident_confidence, conf);
        for person in &mut f.people {
            person.bbox_px = bbox(person.bbox_px);
            person.keypoints = person.keypoints.iter().map(|k| [quantise(k[0], px), quantise(k[1], px), quantise(k[2], conf)]).collect();
            person.posture_confidence = quantise(person.posture_confidence, conf);
            person.position = pos(person.position);
        }
        f.walker = f.walker.as_ref().map(object);
        f.robot = f.robot.as_ref().map(object);
    }
    site
}

/// The site copy of an apartment's recording: its frames reduced by
/// vigil-day's keyframe encoder, so that the web's frame blend replays every
/// dropped frame within `tol` (`keyframes::worst_violation` ≤ 1). Frames with
/// a LiDAR scan are kept exactly, scan included (the resident view's LiDAR
/// layer). Everything else of the recording is unchanged.
pub fn site_recording(rec: &Recording, tol: Tolerances) -> Recording {
    let mut enc = KeyframeEncoder::new(tol).keeping_scans();
    for f in &rec.frames {
        enc.push(f);
    }
    let mut site = Recording { frames: Vec::new(), ..rec.clone() };
    site.frames = enc.finish();
    site
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    std::fs::write(path, bytes).map_err(|e| format!("write {}: {e}", path.display()))
}

/// Writes one JSON file into `out_dir` and, if given, its gzip into `site_dir`.
fn emit(file: String, json: &[u8], out_dir: &Path, site_dir: Option<&Path>) -> Result<Written, String> {
    write(&out_dir.join(&file), json)?;
    let site_bytes = match site_dir {
        Some(dir) => {
            let gz = gzip(json)?;
            write(&dir.join(format!("{file}.gz")), &gz)?;
            Some(gz.len())
        }
        None => None,
    };
    Ok(Written { sha256: sha256_hex(json), json_bytes: json.len(), site_bytes, file, site: None })
}

/// Writes a file whose site copy is a reduction of it: the full JSON into
/// `out_dir`, the reduced JSON's gzip into `site_dir` if given.
fn emit_reduced(
    file: String,
    json: &[u8],
    site_json: &[u8],
    copy: impl FnOnce(String, usize) -> SiteCopy,
    out_dir: &Path,
    site_dir: Option<&Path>,
) -> Result<Written, String> {
    write(&out_dir.join(&file), json)?;
    let site_bytes = match site_dir {
        Some(dir) => {
            let gz = gzip(site_json)?;
            write(&dir.join(format!("{file}.gz")), &gz)?;
            Some(gz.len())
        }
        None => None,
    };
    Ok(Written {
        sha256: sha256_hex(json),
        json_bytes: json.len(),
        site_bytes,
        site: Some(copy(sha256_hex(site_json), site_json.len())),
        file,
    })
}

/// An apartment recording and its keyframed site copy.
fn emit_apartment(file: String, rec: &Recording, out_dir: &Path, site_dir: Option<&Path>) -> Result<Written, String> {
    let tol = Tolerances::default();
    let site = site_recording(rec, tol);
    let copy = |sha256, json_bytes| SiteCopy {
        sha256,
        json_bytes,
        method: KEYFRAMED,
        frames: site.frames.len(),
        source_frames: rec.frames.len(),
        steps: tol.listed(),
    };
    emit_reduced(file, &to_json(rec)?, &to_json(&site)?, copy, out_dir, site_dir)
}

/// An apartment's camera perception and its quantised site copy.
fn emit_perception(file: String, p: &PerceptionRecording, out_dir: &Path, site_dir: Option<&Path>) -> Result<Written, String> {
    let site = site_perception(p);
    let copy = |sha256, json_bytes| SiteCopy {
        sha256,
        json_bytes,
        method: QUANTISED,
        frames: site.frames.len(),
        source_frames: p.frames.len(),
        steps: PERCEPTION_STEPS.iter().map(|&(n, s, u)| (n, s as f64, u)).collect(),
    };
    emit_reduced(file, &to_json(p)?, &to_json(&site)?, copy, out_dir, site_dir)
}

/// The JSON every file of a run is written as (compact serde_json).
pub fn to_json<T: serde::Serialize>(v: &T) -> Result<Vec<u8>, String> {
    serde_json::to_vec(v).map_err(|e| format!("serialise: {e}"))
}

/// The wing's layout alone, as a run's overview carries it: the
/// `WingRecording` fields `layout` and `apartments` (each without its own
/// recording's path), nothing simulated. DEVICES' radio inputs are to read
/// the layout (landing-order row B32). Each apartment also carries its care
/// places (`Wing::care_places`, which a run's overview leaves out): the
/// commissioning the demo's installer enters.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WingLayoutRecord<'a> {
    pub layout: &'a vigil_contract::Layout,
    pub apartments: Vec<vigil_contract::WingApartment>,
}

/// Where the committed copy of the wing's layout record lives, from the
/// repository root (`vigil_wing_record --layout-only`; read with
/// vigil-contract `fixtures::read_json_bytes`, the fixtures' one reader).
pub const LAYOUT_FIXTURE: &str = "fixtures/wing/layout.json";

/// The wing's layout record (`WingLayoutRecord`) of `wing` as the committed
/// fixture is written: pretty JSON (struct field order), a final newline.
pub fn layout_record_json(wing: &crate::layout::Wing) -> Result<Vec<u8>, String> {
    let apartments = wing
        .apartments()
        .into_iter()
        .enumerate()
        .map(|(slot, a)| vigil_contract::WingApartment { places: Some(wing.care_places(slot)), ..a })
        .collect();
    let rec = WingLayoutRecord { layout: &wing.layout, apartments };
    let mut out = serde_json::to_vec_pretty(&rec).map_err(|e| format!("serialise: {e}"))?;
    out.push(b'\n');
    Ok(out)
}

/// Write a run: every apartment's recording, perception and that
/// perception's timing (when the run kept frames), the night's logs, then the
/// wing's overview, which names each apartment's site file and its sha256.
/// Every file but the timing is the same bytes on every run of the same
/// inputs. Returns what was written, apartments first. A commissioning run
/// with uncalibrated aid places gets no site copies (`site_dir`): it is
/// refused before anything is written.
pub fn write_run(run: &mut HomeRun, out_dir: &Path, site_dir: Option<&Path>) -> Result<Vec<Written>, String> {
    if let Some(d) = site_dir {
        publishable(&run.uncalibrated_aid_places, d)?;
    }
    std::fs::create_dir_all(out_dir).map_err(|e| format!("{}: {e}", out_dir.display()))?;
    if let Some(d) = site_dir {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    let run_id = run.wing.meta.id.clone();
    let mut written = Vec::new();
    let with_frames = run.apartments.iter().any(|(r, _)| !r.frames.is_empty());
    if with_frames && run.perception_timing.len() != run.apartments.len() {
        return Err(format!("{} perception timings for {} apartments", run.perception_timing.len(), run.apartments.len()));
    }
    let apartments = run.apartments.iter().zip(&run.perception_timing).zip(run.wing.apartments.iter_mut());
    for (((rec, perception), timing), info) in apartments.filter(|_| with_frames) {
        let file = apartment_file(&run_id, &info.id);
        let w = emit_apartment(file.clone(), rec, out_dir, site_dir)?;
        info.recording = Some(site_path(&file));
        // What the website plays and pins: the site copy.
        info.recording_sha256 = w.site.as_ref().map(|s| s.sha256.clone());
        written.push(w);
        written.push(emit_perception(perception_file(&rec.meta.id), perception, out_dir, site_dir)?);
        if timing.recording != perception.recording || timing.frames.len() != perception.frames.len() {
            return Err(format!(
                "{}: the timing is of {} with {} frames, the perception of {} with {}",
                rec.meta.id,
                timing.recording,
                timing.frames.len(),
                perception.recording,
                perception.frames.len()
            ));
        }
        written.push(emit(perception_timing_file(&rec.meta.id), &to_json(timing)?, out_dir, site_dir)?);
    }
    written.push(emit(log_file(&run_id), &to_json(&run.logs)?, out_dir, site_dir)?);
    written.push(emit(wing_file(&run_id), &to_json(&run.wing)?, out_dir, site_dir)?);
    Ok(written)
}

/// A run's stamp (vigil-provenance): the commit its code is at, or a draft's none.
pub use vigil_provenance::Stamp;

/// Where a run's files came from, as every manifest entry of the run records it (ledger N-29
/// (3)): the run's stamp, taken before anything ran (`vigil_provenance::stamp`), the command,
/// its inputs by content, a commissioning run's uncalibrated aid places and the renderer. None
/// of it is asked of git. The folder manifests are written by vigil-day's provenance module, the
/// one writer of a folder's manifest.json (vigil-day records the day file there too).
#[derive(Clone, Debug)]
pub struct Provenance {
    pub stamp: Stamp,
    /// The command line as a record keeps it (vigil-provenance `recorded_command`); a value, so
    /// a run that continues another can record that run's.
    pub command: String,
    /// Input file, tree-relative → its sha256 (`run_inputs`, vigil-provenance `inputs`).
    pub inputs: std::collections::BTreeMap<String, String>,
    /// A commissioning run's aid places without their calibration, per apartment
    /// (`HomeRun::uncalibrated_aid_places`); empty for any other run.
    pub uncalibrated_aid_places: Vec<vigil_contract::UncalibratedAidPlace>,
    /// The renderer that made the run's camera images ("cpu" or "gpu",
    /// `HomeRun::cost.camera_backend`); None for a run that renders nothing.
    pub render_backend: Option<String>,
}

impl Provenance {
    /// This process's run: `stamp`, its command line, and `inputs` by content in the tree the
    /// binary was built from (a symlink, a missing file or one outside that tree is refused).
    pub fn of_run(stamp: Stamp, inputs: &[PathBuf]) -> Result<Provenance, String> {
        Ok(Provenance {
            stamp,
            command: vigil_provenance::recorded_command(std::env::args()),
            inputs: vigil_provenance::inputs(inputs)?,
            uncalibrated_aid_places: Vec::new(),
            render_backend: None,
        })
    }

    /// Why the run's files may not be published (None: they may), by vigil-contract's one rule
    /// (`publish_refusal_for`): a draft run's, then a commissioning run's.
    pub fn publish_refusal(&self) -> Option<String> {
        vigil_contract::publish_refusal_for(self.stamp.commit(), self.stamp == Stamp::Draft, &self.uncalibrated_aid_places)
    }
}

/// The files a run of `cfg` reads that change what it records: the World's one list
/// (`vigil_world::inputs::files`) and the sleep model the run was given (`--sleep-model`).
pub fn run_inputs(cfg: &crate::sim::WingConfig, sleep_model: Option<&Path>) -> Result<Vec<PathBuf>, String> {
    let mut files = vigil_world::inputs::files(&cfg.world())?;
    files.extend(sleep_model.map(Path::to_path_buf));
    Ok(files)
}

/// Err when a run with these uncalibrated aid places would be published
/// into the site folder `site` (vigil-contract `commissioning_refusal`).
/// Every site copy of a run is written through `write_run`, which refuses
/// here; every site manifest entry through `update_manifest`, which refuses
/// by the whole rule, the run's stamp included.
fn publishable(uncalibrated: &[vigil_contract::UncalibratedAidPlace], site: &Path) -> Result<(), String> {
    match vigil_contract::commissioning_refusal(uncalibrated) {
        Some(why) => Err(format!("{}: {why}", site.display())),
        None => Ok(()),
    }
}

/// Merge this run's files into `dir/manifest.json` (one entry per file the
/// directory holds, keyed by name; other generators' entries are kept).
/// The site folder's (`gz`) refuses a draft run's entries and a
/// commissioning run's (`Provenance::publish_refusal`), before it is touched.
pub fn update_manifest(dir: &Path, gz: bool, written: &[Written], prov: &Provenance) -> Result<PathBuf, String> {
    if gz {
        if let Some(why) = prov.publish_refusal() {
            return Err(format!("{}: {why}", dir.display()));
        }
    }
    let entries: Vec<(String, SiteFileEntry)> = written
        .iter()
        .map(|w| (if gz { format!("{}.gz", w.file) } else { w.file.clone() }, site_file_entry(w, gz, prov)))
        .collect();
    vigil_day::provenance::update_manifest(dir, &entries)
}

/// The manifest entry of a written file (vigil-contract `SiteFileEntry`): in
/// the site folder (`gz`) a reduced copy names its own sha256 and its
/// source's; in the run folder the full file names its site copy's.
pub fn site_file_entry(w: &Written, gz: bool, prov: &Provenance) -> SiteFileEntry {
    let reduction = w.site.as_ref().map(|s| Reduction {
        method: s.method.into(),
        frames: s.frames as u32,
        source_frames: s.source_frames as u32,
        steps: s
            .steps
            .iter()
            .map(|&(name, value, unit)| DesignValue {
                name: name.into(),
                value: value as f32,
                unit: unit.into(),
                kind: ProvenanceKind::Design,
                note: match s.method {
                    KEYFRAMED => "keyframe tolerance (vigil_day::keyframes::Tolerances)".into(),
                    _ => "quantisation step of the perception site copy (output::PERCEPTION_STEPS)".into(),
                },
            })
            .collect(),
    });
    let (sha256, json_bytes, source_sha256, site_sha256) = match (&w.site, gz) {
        // The site file is the reduced copy; the run folder's full JSON is its source.
        (Some(s), true) => (s.sha256.clone(), s.json_bytes, Some(w.sha256.clone()), None),
        (Some(s), false) => (w.sha256.clone(), w.json_bytes, None, Some(s.sha256.clone())),
        (None, _) => (w.sha256.clone(), w.json_bytes, None, None),
    };
    SiteFileEntry {
        sha256,
        json_bytes: json_bytes as u64,
        bytes: if gz { w.site_bytes.map(|b| b as u64) } else { None },
        source_sha256,
        site_sha256,
        reduction,
        generator: format!("vigil-wing {}", env!("CARGO_PKG_VERSION")),
        command: prov.command.clone(),
        commit: prov.stamp.commit().map(str::to_owned),
        draft: prov.stamp == Stamp::Draft,
        inputs: prov.inputs.clone(),
        uncalibrated_aid_places: prov.uncalibrated_aid_places.clone(),
        render_backend: prov.render_backend.clone(),
    }
}

/// Read a recording JSON file, plain or gzip (by its magic bytes).
pub fn read_json_bytes(path: &PathBuf) -> Result<Vec<u8>, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if bytes.starts_with(&[0x1f, 0x8b]) {
        gunzip(&bytes)
    } else {
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

    /// A stamped run's provenance, as `Provenance::of_run` gives it.
    fn stamped() -> Provenance {
        Provenance {
            stamp: Stamp::Commit(SHA.into()),
            command: "vigil_wing_record --date 2026-11-11 --out-dir code/target/regen/home".into(),
            inputs: [("perception/models/vigilnet_int8.onnx".to_string(), "ef".repeat(32))].into(),
            uncalibrated_aid_places: Vec::new(),
            render_backend: Some("cpu".into()),
        }
    }

    /// The entries of a run's files carry its stamp, command and inputs: a stamped run's its
    /// commit and no draft field, a draft run's `"draft": true` and no commit. Built twice from
    /// the same written files, stamp, command and inputs, they are the same bytes. The site
    /// manifest refuses a draft run's entries before it touches the folder (the recorder
    /// refuses `--draft --site-dir` before anything runs).
    #[test]
    fn a_runs_entries_carry_its_stamp_and_a_draft_never_reaches_the_site() {
        let full = Written { file: "wing_night_apt-1.json".into(), sha256: "ab".repeat(32), json_bytes: 10, site_bytes: Some(4), site: None };
        let written = [full.clone(), Written { file: "wing_night_log.json".into(), ..full }];
        let entries = |prov: &Provenance, gz| written.iter().map(|w| serde_json::to_vec(&site_file_entry(w, gz, prov)).unwrap()).collect::<Vec<_>>();
        for gz in [false, true] {
            assert_eq!(entries(&stamped(), gz), entries(&stamped(), gz), "same stamp, command and inputs, same bytes");
        }
        let draft = Provenance { stamp: Stamp::Draft, command: "vigil_wing_record --date 2026-11-11 --out-dir X --draft".into(), ..stamped() };
        for w in &written {
            let s = serde_json::to_value(site_file_entry(w, false, &stamped())).unwrap();
            assert_eq!((s["commit"].as_str(), s.get("draft")), (Some(SHA), None), "{s}");
            assert_eq!(s["inputs"]["perception/models/vigilnet_int8.onnx"], "ef".repeat(32));
            let d = serde_json::to_value(site_file_entry(w, false, &draft)).unwrap();
            assert_eq!((d.get("commit"), &d["draft"]), (None, &serde_json::Value::Bool(true)), "{d}");
            assert_eq!(site_file_entry(w, false, &draft).publish_refusal().as_deref(), Some(vigil_contract::DRAFT_REFUSAL));
        }
        assert_eq!(draft.publish_refusal().as_deref(), Some(vigil_contract::DRAFT_REFUSAL));
        assert_eq!(stamped().publish_refusal(), None);
        let site = Path::new(env!("CARGO_MANIFEST_DIR")).join("not-a-site-folder");
        let err = update_manifest(&site, true, &written, &draft).unwrap_err();
        assert_eq!(err, format!("{}: {}", site.display(), vigil_contract::DRAFT_REFUSAL));
        assert!(!site.exists(), "the refusal wrote into the site folder");
    }

    /// Every manifest entry of a commissioning run lists its uncalibrated aid
    /// places; a normal run's entries have no such field. The site manifest
    /// refuses a commissioning run before it touches the folder.
    #[test]
    fn a_commissioning_runs_entries_list_its_places_and_the_site_manifest_refuses_them() {
        let w = Written { file: "wing_night_log.json".into(), sha256: "ab".repeat(32), json_bytes: 10, site_bytes: Some(4), site: None };
        let normal = stamped();
        let plain = serde_json::to_value(site_file_entry(&w, false, &normal)).unwrap();
        assert!(plain.get("uncalibratedAidPlaces").is_none(), "{plain}");
        let place = vigil_contract::UncalibratedAidPlace {
            apartment_id: "apt-4".into(),
            place: "the walker's parking place".into(),
            at: [2.95, 1.15],
            reason: vigil_contract::UncalibratedReason::NoRow,
        };
        let commissioning = Provenance { uncalibrated_aid_places: vec![place.clone()], ..normal };
        for gz in [false, true] {
            let entry = site_file_entry(&w, gz, &commissioning);
            assert_eq!(entry.uncalibrated_aid_places, vec![place.clone()]);
            assert!(entry.publish_refusal().is_some_and(|why| why.contains("not publishable")));
        }
        let site = Path::new(env!("CARGO_MANIFEST_DIR")).join("not-a-site-folder");
        let err = update_manifest(&site, true, std::slice::from_ref(&w), &commissioning).unwrap_err();
        assert!(err.contains("commissioning run: uncalibrated aid places the walker's parking place") && err.ends_with("; not publishable"), "{err}");
        assert!(!site.exists(), "the refusal wrote into the site folder");
    }

    #[test]
    fn gzip_is_deterministic_and_round_trips() {
        let json = br#"{"a":[1,2,3],"b":"night"}"#.repeat(50);
        let a = gzip(&json).unwrap();
        let b = gzip(&json).unwrap();
        assert_eq!(a, b, "same input, same bytes");
        assert!(a.len() < json.len() / 5);
        assert_eq!(gunzip(&a).unwrap(), json);
    }

    #[test]
    fn names_follow_the_site_conventions() {
        assert_eq!(apartment_file("wing_night", "apt-3"), "wing_night_apt-3.json");
        assert_eq!(perception_file("wing_night_apt-3"), "wing_night_apt-3_perception.json");
        assert_eq!(perception_timing_file("wing_night_apt-3"), "wing_night_apt-3_perception_timing.json");
        assert_eq!(timing_beside(Path::new("d/a_perception.json")), Path::new("d/a_perception_timing.json"));
        assert_eq!(timing_beside(Path::new("closed_loop_qnx_perception.json")), Path::new("closed_loop_qnx_perception_timing.json"));
        assert_eq!(log_file("wing_routine_n03"), "wing_routine_n03_log.json");
        assert_eq!(site_path("wing_night.json"), "recordings/wing_night.json.gz");
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
