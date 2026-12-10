//! Two home runs' written files, compared: the one comparison of two runs
//! (`vigil_run_diff`; the crate's run tests, tests/reproducible_outputs.rs
//! and tests/checkpoint_resume.rs, call `compare` too). A run is its folders
//! as `output::write_run` writes them: the run folder and, if the run wrote
//! one, the site folder.
//!
//! - Compared: each folder's file names, each file's bytes, and the folder's
//!   `manifest.json` entry by entry, every field (`command`, `commit` and
//!   the rest as they stand).
//! - On a byte difference the file is read as its contract type, known by
//!   its name (`output`'s names): the wing's `WingRecording`, each
//!   apartment's `Recording` and `PerceptionRecording`, the night's
//!   `HomeNightLog`; a site copy (`.gz`) inflated. Each stream is compared
//!   record by record in order (record i with record i, by its JSON), the
//!   rest of the file field by field. Reported: the counts per stream, every
//!   differing field of every differing record (t, apartment, field, A, B)
//!   and the first divergence per apartment. A file whose name gives no type
//!   is compared as JSON, else as bytes.
//! - Left out, and nothing else. (1) Each apartment's perception timing
//!   (`*_perception_timing.json`, `.json.gz` on the site:
//!   `output::perception_timing_file`, the host's wall clock): its bytes and
//!   its manifest entry. Both runs must still have the file and the entry.
//!   (2) `resumedFrom` in the resumed run's manifest entries (`Side`), where
//!   every entry must carry it. In the other run's entries it is a field
//!   like any other, so it differs there.
//!
//! It generalises vigil-hil's one-apartment `closed_loop::compare`, which
//! takes each perception frame whole with its latency apart, to every file
//! of the home, with no tolerance. `check` holds its own cases on synthetic
//! run folders (`vigil_run_diff --check`) and builds no home.

use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use vigil_contract::{ApartmentNightLog, HomeNightLog, PerceptionRecording, Recording, WingRecording};

pub mod check;

/// A folder's files by name, as `output::write_run` writes a run folder or a
/// site folder (flat).
pub type Folder = BTreeMap<String, Vec<u8>>;

/// One run's written files: its run folder and, if it wrote one, its site folder.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Run {
    pub out: Folder,
    pub site: Option<Folder>,
}

/// Which run was resumed from a checkpoint (`vigil_run_diff --resumed a|b`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    A,
    B,
}

/// A folder's manifest (vigil-day `provenance::update_manifest`).
pub const MANIFEST: &str = "manifest.json";
/// The manifest entry field a resumed run's entries carry (row A1b).
pub const RESUMED_FROM: &str = "resumedFrom";
/// How many differences the text report lists; the JSON report lists all.
pub const TEXT_CAP: usize = 40;
/// Record fields that give a record's time, innermost first found.
const TIME_KEYS: [&str; 4] = ["t", "t0", "openedT", "alertedT"];

/// An apartment's perception timing file, in the run folder or the site folder.
pub fn is_timing(name: &str) -> bool {
    name.ends_with("_perception_timing.json") || name.ends_with("_perception_timing.json.gz")
}

/// Every file in `dir`, by name. Err: the folder or a file cannot be read, or
/// it holds a folder (a run folder is flat).
pub fn read_folder(dir: &Path) -> Result<Folder, String> {
    let mut out = Folder::new();
    for e in std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let path = e.map_err(|e| format!("{}: {e}", dir.display()))?.path();
        if path.is_dir() {
            return Err(format!("{}: a folder inside a run folder, which output::write_run writes flat", path.display()));
        }
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        out.insert(path.file_name().unwrap_or_default().to_string_lossy().into_owned(), bytes);
    }
    Ok(out)
}

/// What a file is, by its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Kind {
    #[serde(rename = "manifest")]
    Manifest,
    PerceptionTiming,
    WingRecording,
    Recording,
    PerceptionRecording,
    HomeNightLog,
    #[serde(rename = "untyped")]
    Untyped,
}

/// How a file compared.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    Identical,
    /// A perception timing file in both runs: not compared.
    Excluded,
    /// A manifest whose bytes differ only in what is left out.
    EqualAfterExclusions,
    Differs,
    OnlyInA,
    OnlyInB,
}

/// One stream of a file whose bytes differ: its records in each run, and how
/// many record pairs differ.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamCount {
    pub stream: String,
    pub a: usize,
    pub b: usize,
    pub differing: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileOutcome {
    /// "out" or "site".
    pub folder: String,
    pub file: String,
    pub kind: Kind,
    pub outcome: Outcome,
    /// For a file whose bytes differ, each stream compared.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub streams: Vec<StreamCount>,
}

/// One difference: a field of a record of a stream of a file, or a whole
/// record, or a whole file.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Difference {
    pub folder: String,
    pub file: String,
    /// The stream ("events", "apt-3/breathing"); "(rest)" for the file's
    /// other fields, "files" for a manifest's entries, "(manifest)" for its
    /// other fields, "(json)" for an untyped JSON file, "(file)" or
    /// "(bytes)" for a whole file.
    pub stream: String,
    /// The record: its index in the stream ("#12"), a manifest entry's file name, or empty.
    pub record: String,
    /// The record's time, s (its own `t`, `t0`, `openedT` or `alertedT`, or its frame's).
    pub t: Option<f64>,
    /// The record's apartment (its own `apartmentId`, else the file's).
    pub apartment: Option<String>,
    /// The field's path in the record; empty: the whole record.
    pub field: String,
    /// The value in each run; absent: the run has no such field, record or file.
    pub a: Option<Value>,
    pub b: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// Two runs compared.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunDiff {
    pub resumed: Option<Side>,
    /// No difference after what is left out.
    pub identical: bool,
    /// Manifest entries of the resumed run whose `resumedFrom` was left out.
    pub resumed_from_left_out: usize,
    pub files: Vec<FileOutcome>,
    /// Per apartment (none: the home's files, the manifests), its earliest difference.
    pub first_divergence: Vec<Difference>,
    pub differences: Vec<Difference>,
}

/// `a` and `b` compared, `resumed` the run resumed from a checkpoint, if one
/// was. Err: an input that is not what `write_run` writes (a manifest or a
/// typed file that does not read, a site copy that does not inflate), or a
/// site folder for one run only.
pub fn compare(a: &Run, b: &Run, resumed: Option<Side>) -> Result<RunDiff, String> {
    let mut diff = RunDiff { resumed, identical: true, resumed_from_left_out: 0, files: Vec::new(), first_divergence: Vec::new(), differences: Vec::new() };
    compare_folder("out", &a.out, &b.out, &mut diff)?;
    match (&a.site, &b.site) {
        (Some(x), Some(y)) => compare_folder("site", x, y, &mut diff)?,
        (None, None) => {}
        _ => return Err("a site folder for one run only: give both runs' or neither".into()),
    }
    diff.identical = diff.differences.is_empty();
    diff.first_divergence = first_divergence(&diff.differences);
    Ok(diff)
}

/// The run ids of a folder pair, longest first: every `<run>_log.json` (or
/// `.json.gz`) either run holds (`output::log_file`).
fn run_ids<'a>(names: impl Iterator<Item = &'a String>) -> Vec<String> {
    let mut ids: Vec<String> = names.filter_map(|n| n.strip_suffix(".gz").unwrap_or(n).strip_suffix("_log.json").map(String::from)).collect();
    ids.sort_by(|x, y| y.len().cmp(&x.len()).then(x.cmp(y)));
    ids.dedup();
    ids
}

/// A file's kind by `output`'s names, and the apartment of an apartment's file.
fn classify(name: &str, runs: &[String]) -> (Kind, Option<String>) {
    if name == MANIFEST {
        return (Kind::Manifest, None);
    }
    if is_timing(name) {
        return (Kind::PerceptionTiming, None);
    }
    let Some(stem) = name.strip_suffix(".gz").unwrap_or(name).strip_suffix(".json") else {
        return (Kind::Untyped, None);
    };
    for run in runs {
        if stem == run {
            return (Kind::WingRecording, None);
        }
        if stem.strip_prefix(run.as_str()) == Some("_log") {
            return (Kind::HomeNightLog, None);
        }
        if let Some(rest) = stem.strip_prefix(run.as_str()).and_then(|r| r.strip_prefix('_')) {
            return match rest.strip_suffix("_perception") {
                Some(apt) => (Kind::PerceptionRecording, Some(apt.to_string())),
                None => (Kind::Recording, Some(rest.to_string())),
            };
        }
    }
    (Kind::Untyped, None)
}

fn compare_folder(folder: &str, a: &Folder, b: &Folder, diff: &mut RunDiff) -> Result<(), String> {
    let runs = run_ids(a.keys().chain(b.keys()));
    for name in a.keys().chain(b.keys()).collect::<BTreeSet<_>>() {
        let (kind, apartment) = classify(name, &runs);
        let mut walk = Walk { folder, file: name, apartment, streams: Vec::new(), found: Vec::new() };
        let outcome = match (a.get(name), b.get(name)) {
            (Some(_), Some(_)) if kind == Kind::PerceptionTiming => Outcome::Excluded,
            (Some(x), Some(y)) if kind == Kind::Manifest => {
                diff.resumed_from_left_out += walk.manifest(x, y, diff.resumed)?;
                match (walk.found.is_empty(), x == y) {
                    (false, _) => Outcome::Differs,
                    (true, true) => Outcome::Identical,
                    (true, false) => Outcome::EqualAfterExclusions,
                }
            }
            (Some(x), Some(y)) if x == y => Outcome::Identical,
            (Some(x), Some(y)) => {
                walk.file_bytes(kind, x, y)?;
                Outcome::Differs
            }
            (x, y) => {
                let size = |v: Option<&Vec<u8>>| v.map(|v| Value::from(v.len()));
                walk.push("(file)", String::new(), &Ctx::default(), String::new(), size(x), size(y), Some("bytes, in one run only".into()));
                if x.is_some() {
                    Outcome::OnlyInA
                } else {
                    Outcome::OnlyInB
                }
            }
        };
        diff.files.push(FileOutcome { folder: folder.into(), file: name.clone(), kind, outcome, streams: walk.streams });
        diff.differences.extend(walk.found);
    }
    Ok(())
}

/// A record's time and apartment, as known at a point of the walk.
#[derive(Clone, Debug, Default)]
struct Ctx {
    t: Option<f64>,
    apartment: Option<String>,
}

fn time_of(o: &Map<String, Value>) -> Option<f64> {
    TIME_KEYS.iter().find_map(|k| o.get(*k).and_then(Value::as_f64))
}

fn apartment_of(o: &Map<String, Value>) -> Option<String> {
    o.get("apartmentId").and_then(Value::as_str).map(String::from)
}

impl Ctx {
    /// Inside an object: its own time and apartment where it has them.
    fn within(&self, o: &Map<String, Value>) -> Ctx {
        Ctx { t: time_of(o).or(self.t), apartment: apartment_of(o).or_else(|| self.apartment.clone()) }
    }

    /// A record's: its own fields, else those of the objects directly inside
    /// it (a wing event's `event.t`, an episode update's `episode.apartmentId`).
    fn of_record(&self, v: &Value) -> Ctx {
        let Some(o) = v.as_object() else { return self.clone() };
        let inner: Vec<&Map<String, Value>> = o.values().filter_map(Value::as_object).collect();
        Ctx {
            t: time_of(o).or_else(|| inner.iter().find_map(|i| time_of(i))).or(self.t),
            apartment: apartment_of(o).or_else(|| inner.iter().find_map(|i| apartment_of(i))).or_else(|| self.apartment.clone()),
        }
    }
}

/// Equal as written: numbers by their JSON text (`-0.0` is not `0.0`).
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.to_string() == y.to_string(),
        _ => a == b,
    }
}

/// Every differing leaf of `a` against `b` below `path`, into `sink`:
/// objects key by key, arrays of one length index by index, anything else whole.
fn leaves(path: &str, ctx: &Ctx, a: Option<&Value>, b: Option<&Value>, sink: &mut dyn FnMut(String, &Ctx, Option<Value>, Option<Value>)) {
    match (a, b) {
        (None, None) => {}
        (Some(Value::Object(x)), Some(Value::Object(y))) => {
            let c = ctx.within(x);
            for k in x.keys().chain(y.keys()).collect::<BTreeSet<_>>() {
                let p = if path.is_empty() { k.clone() } else { format!("{path}.{k}") };
                leaves(&p, &c, x.get(k), y.get(k), sink);
            }
        }
        (Some(Value::Array(x)), Some(Value::Array(y))) if x.len() == y.len() => {
            for (i, (p, q)) in x.iter().zip(y).enumerate() {
                leaves(&format!("{path}[{i}]"), ctx, Some(p), Some(q), sink);
            }
        }
        (Some(x), Some(y)) if same(x, y) => {}
        _ => sink(path.to_string(), ctx, a.cloned(), b.cloned()),
    }
}

/// A value's JSON as `output::to_json` writes it.
fn json<T: Serialize>(v: &T) -> Result<Vec<u8>, String> {
    serde_json::to_vec(v).map_err(|e| format!("serialise: {e}"))
}

/// That JSON read back: the numbers as written (an f32 `1.2` stays 1.2).
fn value(bytes: &[u8]) -> Result<Value, String> {
    serde_json::from_slice(bytes).map_err(|e| format!("read back: {e}"))
}

/// A file's comparison, gathering its stream counts and differences.
struct Walk<'a> {
    folder: &'a str,
    file: &'a str,
    /// The file's apartment (an apartment's recording or perception).
    apartment: Option<String>,
    streams: Vec<StreamCount>,
    found: Vec<Difference>,
}

impl Walk<'_> {
    #[allow(clippy::too_many_arguments)]
    fn push(&mut self, stream: &str, record: String, ctx: &Ctx, field: String, a: Option<Value>, b: Option<Value>, note: Option<String>) {
        let (folder, file) = (self.folder.to_string(), self.file.to_string());
        self.found.push(Difference { folder, file, stream: stream.into(), record, t: ctx.t, apartment: ctx.apartment.clone(), field, a, b, note });
    }

    fn base(&self, apartment: Option<&str>) -> Ctx {
        Ctx { t: None, apartment: apartment.map(String::from).or_else(|| self.apartment.clone()) }
    }

    /// Every differing field of `a` against `b` as one record of `stream`;
    /// the whole record if no field shows the difference.
    fn record(&mut self, stream: &str, record: String, base: &Ctx, a: Option<&Value>, b: Option<&Value>) {
        let Some(either) = a.or(b) else { return };
        let ctx = base.of_record(either);
        let before = self.found.len();
        let mut sink = |field, c: &Ctx, x, y| self.push(stream, record.clone(), c, field, x, y, None);
        leaves("", &ctx, a, b, &mut sink);
        if self.found.len() == before {
            self.push(stream, record, &ctx, String::new(), a.cloned(), b.cloned(), Some("the same values, other bytes".into()));
        }
    }

    /// One stream: record i of `a` with record i of `b`, by their JSON.
    fn stream<T: Serialize>(&mut self, stream: &str, apartment: Option<&str>, a: &[T], b: &[T]) -> Result<(), String> {
        let base = self.base(apartment);
        let mut differing = 0;
        for i in 0..a.len().max(b.len()) {
            let (x, y) = (a.get(i).map(json).transpose()?, b.get(i).map(json).transpose()?);
            if x == y {
                continue;
            }
            differing += 1;
            let (x, y) = (x.as_deref().map(value).transpose()?, y.as_deref().map(value).transpose()?);
            self.record(stream, format!("#{i}"), &base, x.as_ref(), y.as_ref());
        }
        self.streams.push(StreamCount { stream: stream.into(), a: a.len(), b: b.len(), differing });
        Ok(())
    }

    /// What is left of each file once its streams are taken out, field by field.
    fn rest<T: Serialize>(&mut self, a: &T, b: &T) -> Result<(), String> {
        let (x, y) = (value(&json(a)?)?, value(&json(b)?)?);
        let base = self.base(None);
        let mut sink = |field, c: &Ctx, p, q| self.push("(rest)", String::new(), c, field, p, q, None);
        leaves("", &base, Some(&x), Some(&y), &mut sink);
        Ok(())
    }

    /// Two files of `kind` whose bytes differ.
    fn file_bytes(&mut self, kind: Kind, a: &[u8], b: &[u8]) -> Result<(), String> {
        let gz = self.file.ends_with(".gz");
        let inflate = |bytes: &[u8], side: &str| match gz {
            true => crate::output::gunzip(bytes).map_err(|e| format!("{side}: {}/{}: {e}", self.folder, self.file)),
            false => Ok(bytes.to_vec()),
        };
        let (x, y) = (inflate(a, "A")?, inflate(b, "B")?);
        if x == y {
            // The same JSON in another gzip: the site copy's gzip is deterministic.
            return Ok(self.bytes("(gzip)", a, b, "the same JSON, other gzip bytes"));
        }
        self.typed(kind, &x, &y)?;
        if self.found.is_empty() {
            match (serde_json::from_slice::<Value>(&x), serde_json::from_slice::<Value>(&y)) {
                (Ok(p), Ok(q)) => {
                    let base = self.base(None);
                    let mut sink = |field, c: &Ctx, p, q| self.push("(json)", String::new(), c, field, p, q, None);
                    leaves("", &base, Some(&p), Some(&q), &mut sink);
                }
                _ => self.bytes("(bytes)", &x, &y, "not JSON"),
            }
        }
        if self.found.is_empty() {
            self.bytes("(bytes)", &x, &y, "the same JSON values, other bytes");
        }
        Ok(())
    }

    /// The whole file: where its bytes first differ, and both sizes.
    fn bytes(&mut self, stream: &str, a: &[u8], b: &[u8], why: &str) {
        let at = a.iter().zip(b).position(|(p, q)| p != q).unwrap_or(a.len().min(b.len()));
        let note = Some(format!("{why}; first differing byte {at}"));
        self.push(stream, String::new(), &Ctx::default(), String::new(), Some(a.len().into()), Some(b.len().into()), note);
    }

    /// A typed file: its streams, then the rest.
    fn typed(&mut self, kind: Kind, a: &[u8], b: &[u8]) -> Result<(), String> {
        fn read<T: serde::de::DeserializeOwned>(bytes: &[u8], side: &str, w: &Walk, kind: Kind) -> Result<T, String> {
            serde_json::from_slice(bytes).map_err(|e| format!("{side}: {}/{}: not a {kind:?}: {e}", w.folder, w.file))
        }
        use std::mem::take;
        match kind {
            Kind::WingRecording => {
                let (mut x, mut y): (WingRecording, WingRecording) = (read(a, "A", self, kind)?, read(b, "B", self, kind)?);
                self.stream("frames", None, &take(&mut x.frames), &take(&mut y.frames))?;
                self.stream("events", None, &take(&mut x.events), &take(&mut y.events))?;
                self.stream("breathing", None, &take(&mut x.breathing), &take(&mut y.breathing))?;
                self.stream("visits", None, &take(&mut x.visits), &take(&mut y.visits))?;
                self.stream("summaries", None, &take(&mut x.summaries), &take(&mut y.summaries))?;
                self.stream("episodes", None, &take(&mut x.episodes), &take(&mut y.episodes))?;
                self.stream("episodeUpdates", None, &take(&mut x.episode_updates), &take(&mut y.episode_updates))?;
                self.stream("staffCommands", None, &take(&mut x.staff_commands), &take(&mut y.staff_commands))?;
                self.rest(&x, &y)
            }
            Kind::Recording => {
                let (mut x, mut y): (Recording, Recording) = (read(a, "A", self, kind)?, read(b, "B", self, kind)?);
                self.stream("frames", None, &take(&mut x.frames), &take(&mut y.frames))?;
                self.stream("events", None, &take(&mut x.events), &take(&mut y.events))?;
                self.stream("breathing", None, &take(&mut x.breathing), &take(&mut y.breathing))?;
                self.stream("episodes", None, &take(&mut x.episodes), &take(&mut y.episodes))?;
                self.stream("radarTraces", None, &take(&mut x.radar_traces), &take(&mut y.radar_traces))?;
                self.rest(&x, &y)
            }
            Kind::PerceptionRecording => {
                let (mut x, mut y): (PerceptionRecording, PerceptionRecording) = (read(a, "A", self, kind)?, read(b, "B", self, kind)?);
                self.stream("frames", None, &take(&mut x.frames), &take(&mut y.frames))?;
                self.rest(&x, &y)
            }
            Kind::HomeNightLog => {
                let (mut x, mut y): (HomeNightLog, HomeNightLog) = (read(a, "A", self, kind)?, read(b, "B", self, kind)?);
                self.stream("visits", None, &take(&mut x.visits), &take(&mut y.visits))?;
                for i in 0..x.apartments.len().max(y.apartments.len()) {
                    self.night(x.apartments.get_mut(i), y.apartments.get_mut(i))?;
                }
                self.rest(&x, &y)
            }
            Kind::Manifest | Kind::PerceptionTiming | Kind::Untyped => Ok(()),
        }
    }

    /// One apartment's night log in each run (none: that run has no such apartment).
    fn night(&mut self, mut a: Option<&mut ApartmentNightLog>, mut b: Option<&mut ApartmentNightLog>) -> Result<(), String> {
        fn pick<T>(l: &mut Option<&mut ApartmentNightLog>, f: impl Fn(&mut ApartmentNightLog) -> &mut Vec<T>) -> Vec<T> {
            l.as_deref_mut().map(|l| std::mem::take(f(l))).unwrap_or_default()
        }
        let id = a.as_deref().or(b.as_deref()).map(|l| l.apartment_id.clone()).unwrap_or_default();
        let apt = Some(id.as_str());
        let s = |name: &str| format!("{id}/{name}");
        self.stream(&s("events"), apt, &pick(&mut a, |l| &mut l.events), &pick(&mut b, |l| &mut l.events))?;
        self.stream(&s("perceived"), apt, &pick(&mut a, |l| &mut l.perceived), &pick(&mut b, |l| &mut l.perceived))?;
        self.stream(&s("breathing"), apt, &pick(&mut a, |l| &mut l.breathing), &pick(&mut b, |l| &mut l.breathing))?;
        self.stream(&s("robot"), apt, &pick(&mut a, |l| &mut l.robot), &pick(&mut b, |l| &mut l.robot))?;
        self.stream(&s("robotLegs"), apt, &pick(&mut a, |l| &mut l.robot_legs), &pick(&mut b, |l| &mut l.robot_legs))?;
        self.stream(&s("episodes"), apt, &pick(&mut a, |l| &mut l.episodes), &pick(&mut b, |l| &mut l.episodes))?;
        let epochs = |l: &mut Option<&mut ApartmentNightLog>| {
            l.as_deref_mut().and_then(|l| l.insights.as_mut()).map(|i| std::mem::take(&mut i.epochs)).unwrap_or_default()
        };
        self.stream(&s("insights.epochs"), apt, &epochs(&mut a), &epochs(&mut b))?;
        self.stream(&s("truth.states"), apt, &pick(&mut a, |l| &mut l.truth.states), &pick(&mut b, |l| &mut l.truth.states))?;
        self.stream(&s("truth.asleep"), apt, &pick(&mut a, |l| &mut l.truth.asleep), &pick(&mut b, |l| &mut l.truth.asleep))?;
        self.stream(&s("truth.inApartment"), apt, &pick(&mut a, |l| &mut l.truth.in_apartment), &pick(&mut b, |l| &mut l.truth.in_apartment))?;
        self.stream(&s("truth.referenceAlerts"), apt, &pick(&mut a, |l| &mut l.truth.reference_alerts), &pick(&mut b, |l| &mut l.truth.reference_alerts))?;
        self.stream(&s("truth.aidDeliveries"), apt, &pick(&mut a, |l| &mut l.truth.aid_deliveries), &pick(&mut b, |l| &mut l.truth.aid_deliveries))?;
        self.stream(&s("truth.pendantPresses"), apt, &pick(&mut a, |l| &mut l.truth.pendant_presses), &pick(&mut b, |l| &mut l.truth.pendant_presses))?;
        Ok(())
    }

    /// Two folder manifests: their entries one by one (the timing files'
    /// left out, each still required in both), then their other fields. The
    /// resumed run's entries lose their `resumedFrom`, which each must have.
    /// Returns how many entries lost it.
    fn manifest(&mut self, a: &[u8], b: &[u8], resumed: Option<Side>) -> Result<usize, String> {
        let read = |bytes: &[u8], side: &str| -> Result<(Map<String, Value>, Map<String, Value>), String> {
            let doc: Value = serde_json::from_slice(bytes).map_err(|e| format!("{side}: {}/{MANIFEST}: not JSON: {e}", self.folder))?;
            let Value::Object(mut doc) = doc else { return Err(format!("{side}: {}/{MANIFEST}: not an object", self.folder)) };
            match doc.remove("files") {
                Some(Value::Object(files)) => Ok((doc, files)),
                _ => Err(format!("{side}: {}/{MANIFEST}: no files object (vigil-day provenance::update_manifest)", self.folder)),
            }
        };
        let ((doc_a, files_a), (doc_b, files_b)) = (read(a, "A")?, read(b, "B")?);
        let mut left_out = 0;
        let mut differing = 0;
        for name in files_a.keys().chain(files_b.keys()).collect::<BTreeSet<_>>() {
            let (x, y) = (files_a.get(name), files_b.get(name));
            if x.is_some() && y.is_some() && is_timing(name) {
                continue;
            }
            let before = self.found.len();
            let mut entry = |e: Option<&Value>, side: Side| -> Option<Value> {
                let mut e = e?.clone();
                if resumed == Some(side) {
                    match e.as_object_mut().and_then(|o| o.remove(RESUMED_FROM)) {
                        Some(v) if !v.is_null() => left_out += 1,
                        _ => {
                            let note = format!("{RESUMED_FROM} absent from the entry of the resumed run ({side:?}), where it must be");
                            self.push("files", name.clone(), &Ctx::default(), RESUMED_FROM.into(), None, None, Some(note));
                        }
                    }
                }
                Some(e)
            };
            let (x, y) = (entry(x, Side::A), entry(y, Side::B));
            let mut sink = |field, c: &Ctx, p, q| self.push("files", name.clone(), c, field, p, q, None);
            leaves("", &Ctx::default(), x.as_ref(), y.as_ref(), &mut sink);
            if self.found.len() > before {
                differing += 1;
            }
        }
        self.streams.push(StreamCount { stream: "files".into(), a: files_a.len(), b: files_b.len(), differing });
        let mut sink = |field, c: &Ctx, p, q| self.push("(manifest)", String::new(), c, field, p, q, None);
        leaves("", &Ctx::default(), Some(&Value::Object(doc_a)), Some(&Value::Object(doc_b)), &mut sink);
        Ok(left_out)
    }
}

/// Per apartment, its earliest difference in time (a timed one before any untimed one).
fn first_divergence(d: &[Difference]) -> Vec<Difference> {
    let mut first: BTreeMap<Option<String>, &Difference> = BTreeMap::new();
    for x in d {
        let e = first.entry(x.apartment.clone()).or_insert(x);
        let earlier = match (x.t, e.t) {
            (Some(p), Some(q)) => p < q,
            (Some(_), None) => true,
            _ => false,
        };
        if earlier {
            *e = x;
        }
    }
    first.into_values().cloned().collect()
}

/// A value as the text report shows it: its JSON, cut at 80 characters.
fn shown(v: &Option<Value>) -> String {
    match v {
        None => "absent".into(),
        Some(v) => {
            let s = v.to_string();
            match s.char_indices().nth(80) {
                Some((i, _)) => format!("{}…", &s[..i]),
                None => s,
            }
        }
    }
}

impl Difference {
    /// The difference on one line: where, then A | B.
    pub fn line(&self) -> String {
        let mut s = format!("{}/{}", self.folder, self.file);
        for part in [&self.stream, &self.record] {
            if !part.is_empty() {
                s += &format!(" {part}");
            }
        }
        let at: Vec<String> = [self.t.map(|t| format!("t {t:.3} s")), self.apartment.clone()].into_iter().flatten().collect();
        if !at.is_empty() {
            s += &format!(" ({})", at.join(", "));
        }
        if !self.field.is_empty() {
            s += &format!(" {}", self.field);
        }
        s += &format!(": {} | {}", shown(&self.a), shown(&self.b));
        if let Some(n) = &self.note {
            s += &format!(" ({n})");
        }
        s
    }
}

impl RunDiff {
    /// Every difference, one line each (empty: the runs agree).
    pub fn lines(&self) -> Vec<String> {
        self.differences.iter().map(Difference::line).collect()
    }

    /// The text report: each folder's files by outcome, each differing
    /// file's streams, the first divergence per apartment, then at most
    /// `cap` differences.
    pub fn text(&self, cap: usize) -> String {
        let mut out = String::new();
        for folder in self.files.iter().map(|f| f.folder.as_str()).collect::<BTreeSet<_>>() {
            let files: Vec<&FileOutcome> = self.files.iter().filter(|f| f.folder == folder).collect();
            let n = |o: Outcome| files.iter().filter(|f| f.outcome == o).count();
            out += &format!(
                "{folder}: {} files: {} identical, {} perception timing (left out), {} manifest equal after the exclusions, {} differ, {} only in A, {} only in B\n",
                files.len(),
                n(Outcome::Identical),
                n(Outcome::Excluded),
                n(Outcome::EqualAfterExclusions),
                n(Outcome::Differs),
                n(Outcome::OnlyInA),
                n(Outcome::OnlyInB)
            );
        }
        if let Some(side) = self.resumed {
            out += &format!("resumed run: {side:?}; {RESUMED_FROM} left out of {} of its manifest entries\n", self.resumed_from_left_out);
        }
        for f in self.files.iter().filter(|f| f.outcome == Outcome::Differs) {
            let streams: Vec<String> = f.streams.iter().map(|s| format!("{} {}/{} ({} differing)", s.stream, s.a, s.b, s.differing)).collect();
            out += &format!("differs: {}/{} ({:?}){}{}\n", f.folder, f.file, f.kind, if streams.is_empty() { "" } else { ": " }, streams.join(", "));
        }
        if !self.first_divergence.is_empty() {
            out += "first divergence, per apartment:\n";
            for d in &self.first_divergence {
                out += &format!("  {}: {}\n", d.apartment.as_deref().unwrap_or("(no apartment)"), d.line());
            }
        }
        if !self.differences.is_empty() {
            match self.differences.len() > cap {
                true => out += &format!("differences: {}, the first {cap} listed (every one in --json):\n", self.differences.len()),
                false => out += &format!("differences: {}:\n", self.differences.len()),
            }
            for d in self.differences.iter().take(cap) {
                out += &format!("  {}\n", d.line());
            }
        }
        out
    }
}

pub const USAGE: &str = "usage: vigil_run_diff A_DIR B_DIR [--site A_SITE B_SITE] [--resumed a|b] [--json OUT]\n       vigil_run_diff --check";

struct Args {
    a: PathBuf,
    b: PathBuf,
    site: Option<(PathBuf, PathBuf)>,
    resumed: Option<Side>,
    json: Option<PathBuf>,
}

/// A value after a flag, never another flag.
fn operand<'a>(it: &mut std::slice::Iter<'a, String>) -> Option<&'a String> {
    it.next().filter(|v| !v.starts_with("--"))
}

/// Ok(None): `--check`.
fn parse(argv: &[String]) -> Result<Option<Args>, String> {
    if argv == ["--check"] {
        return Ok(None);
    }
    let (mut dirs, mut site, mut resumed, mut json) = (Vec::new(), None, None, None);
    let mut it = argv.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--site" if site.is_none() => match (operand(&mut it), operand(&mut it)) {
                (Some(x), Some(y)) => site = Some((x.into(), y.into())),
                _ => return Err("--site takes A_SITE and B_SITE".into()),
            },
            "--resumed" if resumed.is_none() => match operand(&mut it).map(String::as_str) {
                Some("a") => resumed = Some(Side::A),
                Some("b") => resumed = Some(Side::B),
                _ => return Err("--resumed takes a or b".into()),
            },
            "--json" if json.is_none() => match operand(&mut it) {
                Some(p) => json = Some(PathBuf::from(p)),
                None => return Err("--json takes OUT".into()),
            },
            "--check" => return Err("--check takes no other argument".into()),
            o if o.starts_with('-') => return Err(format!("unknown or repeated argument {o}")),
            d => dirs.push(PathBuf::from(d)),
        }
    }
    match <[PathBuf; 2]>::try_from(dirs) {
        Ok([a, b]) => Ok(Some(Args { a, b, site, resumed, json })),
        Err(d) => Err(format!("give A_DIR and B_DIR ({} given)", d.len())),
    }
}

/// The JSON report: the inputs, then the comparison.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Report<'a> {
    a: String,
    b: String,
    site: Option<[String; 2]>,
    #[serde(flatten)]
    diff: &'a RunDiff,
}

fn diff_dirs(args: &Args) -> Result<(u8, String), String> {
    let read = |out: &Path, site: Option<&PathBuf>| -> Result<Run, String> {
        Ok(Run { out: read_folder(out)?, site: site.map(|s| read_folder(s)).transpose()? })
    };
    let a = read(&args.a, args.site.as_ref().map(|s| &s.0))?;
    let b = read(&args.b, args.site.as_ref().map(|s| &s.1))?;
    let diff = compare(&a, &b, args.resumed)?;
    let mut text = format!("A: {}\nB: {}\n", args.a.display(), args.b.display());
    if let Some((x, y)) = &args.site {
        text += &format!("A site: {}\nB site: {}\n", x.display(), y.display());
    }
    text += &diff.text(TEXT_CAP);
    if let Some(path) = &args.json {
        let site = args.site.as_ref().map(|(x, y)| [x.display().to_string(), y.display().to_string()]);
        let report = Report { a: args.a.display().to_string(), b: args.b.display().to_string(), site, diff: &diff };
        let bytes = serde_json::to_vec_pretty(&report).map_err(|e| format!("--json: {e}"))?;
        std::fs::write(path, bytes).map_err(|e| format!("--json {}: {e}", path.display()))?;
        text += &format!("json: {}\n", path.display());
    }
    Ok(match diff.identical {
        true => (0, text + "identical after the exclusions (exit 0)\n"),
        false => (1, text + &format!("{} differences (exit 1)\n", diff.differences.len())),
    })
}

/// `vigil_run_diff` on `argv` (without the program name): the exit code
/// (0 identical after the exclusions, 1 any difference, 2 a usage error or an
/// unreadable input) and the text for stdout (0, 1) or stderr (2).
pub fn cli(argv: &[String]) -> (u8, String) {
    match parse(argv) {
        Err(e) => (2, format!("vigil_run_diff: {e}\n{USAGE}\n")),
        Ok(None) => check::cli(),
        Ok(Some(args)) => diff_dirs(&args).unwrap_or_else(|e| (2, format!("vigil_run_diff: {e}\n"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every file a routine window's run writes is known by `output`'s names,
    /// in the run folder and the site folder; anything else is untyped.
    #[test]
    fn files_are_known_by_the_writers_names() {
        let run = "wing_routine_d08_0313_120s";
        let names: Vec<String> = [
            crate::output::wing_file(run),
            crate::output::log_file(run),
            crate::output::apartment_file(run, "apt-3"),
            crate::output::perception_file(&crate::sim::apartment_recording_id(run, "apt-3")),
            crate::output::perception_timing_file(&crate::sim::apartment_recording_id(run, "apt-3")),
            "day.json".into(),
        ]
        .into();
        let runs = run_ids(names.iter());
        assert_eq!(runs, [run]);
        let apt = Some("apt-3".to_string());
        let want = [
            (Kind::WingRecording, None),
            (Kind::HomeNightLog, None),
            (Kind::Recording, apt.clone()),
            (Kind::PerceptionRecording, apt),
            (Kind::PerceptionTiming, None),
            (Kind::Untyped, None),
        ];
        for (name, kind) in names.iter().zip(&want) {
            assert_eq!(&classify(name, &runs), kind, "{name}");
            assert_eq!(&classify(&format!("{name}.gz"), &runs), kind, "{name}.gz");
        }
        assert_eq!(classify(MANIFEST, &runs).0, Kind::Manifest);
    }

    /// A number differs as written: -0.0 from 0.0, 1.5 from 1.50001; a
    /// record's time and apartment come from its own fields or its frame's.
    #[test]
    fn leaves_compare_numbers_as_written_and_carry_the_records_time() {
        let a = serde_json::json!({ "t": 1.5, "people": [{ "apartmentId": "apt-2", "x": 0.0 }, { "x": 1.5 }] });
        let b = serde_json::json!({ "t": 1.5, "people": [{ "apartmentId": "apt-2", "x": -0.0 }, { "x": 1.50001 }] });
        let mut found = Vec::new();
        let base = Ctx { t: None, apartment: Some("apt-1".into()) };
        leaves("", &base.of_record(&a), Some(&a), Some(&b), &mut |field, c: &Ctx, _, _| found.push((field, c.t, c.apartment.clone())));
        assert_eq!(
            found,
            [("people[0].x".to_string(), Some(1.5), Some("apt-2".to_string())), ("people[1].x".to_string(), Some(1.5), Some("apt-1".to_string()))]
        );
    }
}
