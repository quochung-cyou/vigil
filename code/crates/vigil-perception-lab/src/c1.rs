//! Amendment C1's file, docs/results/perception_realvideo_c1.json
//! (docs/results/perception_realvideo_preregistration.md RV.11): its schema
//! and rules 2-8 in Rust, for vigil_realdata's `--c1 FILE` (RV.7, row R1).
//!
//! - The schema is tools/perception/realgap/c1_schema.json, RV.11's block.
//!   serde reads it: every object denies unknown keys and requires every key
//!   the schema requires (`outcomes` and the two centre-crop entries are
//!   written as null, never left out). What serde cannot state (the consts,
//!   patterns, lengths and bounds) is checked after it (`schema_errors`).
//! - The rules are RV.11's 2-8, as tools/perception/realgap/c1.py states
//!   them (`rule_errors`). They run only on a file the schema accepts.
//! - Every error names its rule, "[schema]" or "[rule N]", as c1.py's do.
//! - Rule 1, the items' hash, is c1.py's alone (RV.7): canonical JSON across
//!   languages is fragile (`1e-05` against `1e-5`, `23.0` against `23`). This
//!   validator compares the sha256 strings c1.py checked. It never hashes the
//!   items.
//! - Stricter than c1.py in two corners: a pattern's `$` is the end of the
//!   text (Python's `re.search` also matches before a final newline), and an
//!   integer past u64 is refused.

use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeSet;
use std::fmt::Display;
use std::path::Path;

/// The file's "schema" value (RV.11's schema, `const`).
pub const SCHEMA: &str = "vigil-realvideo-c1-v1";
/// The development subjects (RV.2.1's split; c1.py `DEV`).
pub const DEV: [&str; 4] = ["subject-02", "subject-05", "subject-07", "subject-08"];
/// The preparation check's (a): this share of the boxes wholly inside the frame (RV.2.1; c1.py `WHOLE_MIN`).
pub const WHOLE_MIN: f64 = 0.99;
/// The preparation check's (b): the boxes' median area at least this share of the frame (RV.2.1; c1.py `AREA_MIN`).
pub const AREA_MIN: f64 = 0.01;
/// Fall videos per development subject (RV.11 rule 7; the dataset's page: five falls each).
pub const FALLS_PER_SUBJECT: usize = 5;
/// Kneeling videos per development subject (RV.11 rule 7; kneeling is one of the five activities).
pub const KNEELING_PER_SUBJECT: usize = 1;
/// The development rules' output, RV.11's second format (c1.py `SOURCE_FORMATS["dev_rules"]`).
pub const DEV_RULES_SCHEMA: &str = "vigil-realvideo-dev-rules-v1";
/// Its keys, in c1.py's order (a test pins them against c1.py's text).
pub const DEV_RULES_KEYS: [&str; 5] = ["schema", "c1_items_sha256", "subjects", "c3_dev", "c4_dev"];
/// The bound of the onset window's two numbers and of first_floor's offset, s (c1_schema.json `maximum`).
const WINDOW_MAX_S: f64 = 5.0;
/// The largest frame rate the schema takes, fps (c1_schema.json `maximum`).
const FPS_MAX: f64 = 120.0;

/// A key the schema requires whose value may be null: present, never left out.
/// (serde would read a missing `Option` as None; this makes it an error.)
pub fn nullable<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    Option::<T>::deserialize(d)
}

/// The whole file.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct C1File {
    pub schema: String,
    pub items: Items,
    pub items_sha256: String,
    /// None until C1's three rules are applied.
    #[serde(deserialize_with = "nullable")]
    pub outcomes: Option<Outcomes>,
}

/// The five decisions (RV.11 "What the items mean").
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Items {
    pub recorded: String,
    pub label_map: std::collections::BTreeMap<String, Truth>,
    pub unlabelled: NoLabel,
    pub empty_label: NoLabel,
    pub excluded: Excluded,
    pub time: Time,
    pub falls: KindRule,
    pub kneeling: KindRule,
    pub first_floor: FirstFloor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Truth {
    Floor,
    NotFloor,
    Ambiguous,
}

/// What a frame without a label file, or with an empty one, is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoLabel {
    NotScored,
    NotFloor,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Excluded {
    /// Seconds before and after each fall's first on-the-floor frame not scored.
    pub onset_window_s: Vec<f64>,
    pub videos: Vec<ExcludedVideo>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExcludedVideo {
    pub subject: String,
    pub activity_folder: String,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Time {
    pub frame_number: FrameNumber,
    pub k0: K0,
    pub fps: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrameNumber {
    NameDigits,
    SortedIndex,
}

/// The time origin: the video's lowest frame number, or a given one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum K0 {
    First,
    Frame(u64),
}

impl<'de> Deserialize<'de> for K0 {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        // The schema's oneOf: the const "first", or an integer at least 0 (a float such as 5.0 is not one).
        match serde_json::Value::deserialize(d)? {
            serde_json::Value::String(s) if s == "first" => Ok(K0::First),
            v => v.as_u64().map(K0::Frame).ok_or_else(|| serde::de::Error::custom(format!("k0 {v} matches neither of oneOf's 2 forms"))),
        }
    }
}

/// A pattern on the activity folder's name and the development videos it matched.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KindRule {
    pub activity_folder_glob: String,
    pub dev_videos: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FirstFloor {
    pub from: String,
    pub offset_s: f64,
}

/// The three rules' numbers (RV.11 "What the outcomes hold").
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Outcomes {
    pub recorded: String,
    pub fit: Fit,
    pub prep_check: PrepChecks,
    pub c3_measure: Measure,
    pub c3_dev: C3Dev,
    pub c4_dev: C4Dev,
    pub sources: Sources,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum Fit {
    #[serde(rename = "pillarbox")]
    Pillarbox,
    #[serde(rename = "centre-crop")]
    CentreCrop,
}

impl Fit {
    /// The name prepared.json and the file write.
    pub fn as_str(self) -> &'static str {
        match self {
            Fit::Pillarbox => "pillarbox",
            Fit::CentreCrop => "centre-crop",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrepChecks {
    pub pillarbox: PrepCheck,
    /// None when the centre crop was not checked.
    #[serde(rename = "centre-crop", deserialize_with = "nullable")]
    pub centre_crop: Option<PrepCheck>,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrepCheck {
    pub boxes: u64,
    pub whole: f64,
    pub median_area: f64,
}

/// C-3's measure (RV.3): the fall alarm, or the floor state's start.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Measure {
    Alarm,
    FloorState,
}

impl Measure {
    /// The name the file writes.
    pub fn as_str(self) -> &'static str {
        match self {
            Measure::Alarm => "alarm",
            Measure::FloorState => "floor_state",
        }
    }
}

/// The oracle on the development falls C1 scores (C-3's measure rule).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct C3Dev {
    pub falls_scored: u64,
    pub oracle_alarm: u64,
    pub oracle_floor_state: u64,
}

/// B0 on the development activity videos C1 scores (C-4's check).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct C4Dev {
    pub videos_scored: u64,
    pub b0_alarm: u64,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sources {
    pub prep_check: SourcePrep,
    pub dev_rules: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourcePrep {
    pub pillarbox: String,
    #[serde(rename = "centre-crop", deserialize_with = "nullable")]
    pub centre_crop: Option<String>,
}

/// "YYYY-MM-DDTHH:MMZ": the schema's `^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}Z$`.
fn is_minute(s: &str) -> bool {
    let shape = b"dddd-dd-ddTdd:ddZ";
    s.len() == shape.len() && s.bytes().zip(shape).all(|(c, &p)| if p == b'd' { c.is_ascii_digit() } else { c == p })
}

/// The schema's `^[0-9a-f]{64}$`.
fn is_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
}

/// The schema's `^subject-0[2578]/.+$` (`.` is any character but a newline).
fn is_dev_video(s: &str) -> bool {
    let Some(rest) = s.strip_prefix("subject-0") else { return false };
    let mut c = rest.chars();
    matches!(c.next(), Some('2' | '5' | '7' | '8')) && c.next() == Some('/') && !c.as_str().is_empty() && !c.as_str().contains('\n')
}

fn within(x: f64, lo: f64, hi: f64) -> bool {
    (lo..=hi).contains(&x)
}

fn need(errs: &mut Vec<String>, ok: bool, at: impl Display, what: impl Display) {
    if !ok {
        errs.push(format!("[schema] $.{at}: {what}"));
    }
}

/// The schema's constraints serde does not state, each error tagged "[schema]".
fn schema_errors(d: &C1File) -> Vec<String> {
    let mut e = Vec::new();
    let it = &d.items;
    need(&mut e, d.schema == SCHEMA, "schema", format!("is not {SCHEMA:?}"));
    need(&mut e, is_minute(&it.recorded), "items.recorded", "is not YYYY-MM-DDTHH:MMZ");
    need(&mut e, !it.label_map.is_empty(), "items.label_map", "has fewer than 1 keys");
    let w = &it.excluded.onset_window_s;
    need(&mut e, w.len() == 2, "items.excluded.onset_window_s", format!("has {} items, not 2", w.len()));
    for (i, x) in w.iter().enumerate() {
        need(&mut e, within(*x, 0.0, WINDOW_MAX_S), format!("items.excluded.onset_window_s[{i}]"), format!("{x} is not in [0, {WINDOW_MAX_S}]"));
    }
    for (i, v) in it.excluded.videos.iter().enumerate() {
        need(&mut e, DEV.contains(&v.subject.as_str()), format!("items.excluded.videos[{i}].subject"), format!("{:?} is not one of {DEV:?}", v.subject));
        need(&mut e, !v.activity_folder.is_empty(), format!("items.excluded.videos[{i}].activity_folder"), "is too short");
        need(&mut e, !v.reason.is_empty(), format!("items.excluded.videos[{i}].reason"), "is too short");
    }
    let fps = it.time.fps;
    need(&mut e, fps > 0.0 && fps <= FPS_MAX, "items.time.fps", format!("{fps} is not in (0, {FPS_MAX}]"));
    for (name, rule, n) in [("falls", &it.falls, DEV.len() * FALLS_PER_SUBJECT), ("kneeling", &it.kneeling, DEV.len() * KNEELING_PER_SUBJECT)] {
        need(&mut e, !rule.activity_folder_glob.is_empty(), format!("items.{name}.activity_folder_glob"), "is too short");
        need(&mut e, rule.dev_videos.len() == n, format!("items.{name}.dev_videos"), format!("has {} items, not {n}", rule.dev_videos.len()));
        for (i, v) in rule.dev_videos.iter().enumerate() {
            need(&mut e, is_dev_video(v), format!("items.{name}.dev_videos[{i}]"), "does not match ^subject-0[2578]/.+$");
        }
    }
    need(&mut e, it.first_floor.from == "first_floor_frame", "items.first_floor.from", "is not \"first_floor_frame\"");
    need(&mut e, within(it.first_floor.offset_s, 0.0, WINDOW_MAX_S), "items.first_floor.offset_s", format!("is not in [0, {WINDOW_MAX_S}]"));
    need(&mut e, is_sha256(&d.items_sha256), "items_sha256", "does not match ^[0-9a-f]{64}$");
    let Some(o) = &d.outcomes else { return e };
    need(&mut e, is_minute(&o.recorded), "outcomes.recorded", "is not YYYY-MM-DDTHH:MMZ");
    for (fit, c) in [("pillarbox", Some(&o.prep_check.pillarbox)), ("centre-crop", o.prep_check.centre_crop.as_ref())] {
        let Some(c) = c else { continue };
        need(&mut e, c.boxes >= 1, format!("outcomes.prep_check.{fit}.boxes"), "is below 1");
        need(&mut e, within(c.whole, 0.0, 1.0), format!("outcomes.prep_check.{fit}.whole"), "is not in [0, 1]");
        need(&mut e, within(c.median_area, 0.0, 1.0), format!("outcomes.prep_check.{fit}.median_area"), "is not in [0, 1]");
    }
    need(&mut e, o.c3_dev.falls_scored >= 1, "outcomes.c3_dev.falls_scored", "is below 1");
    need(&mut e, o.c4_dev.videos_scored >= 1, "outcomes.c4_dev.videos_scored", "is below 1");
    let s = &o.sources;
    for (at, sha) in [("prep_check.pillarbox", Some(&s.prep_check.pillarbox)), ("prep_check.centre-crop", s.prep_check.centre_crop.as_ref()), ("dev_rules", Some(&s.dev_rules))] {
        if let Some(sha) = sha {
            need(&mut e, is_sha256(sha), format!("outcomes.sources.{at}"), "does not match ^[0-9a-f]{64}$");
        }
    }
    e
}

/// `count` reaches num/den of `of`, rounded up (RV.3's thresholds; c1.py `at_least`).
pub fn at_least(count: u64, of: u64, num: u64, den: u64) -> bool {
    count >= crate::realdata::fraction_up(of, num, den)
}

/// RV.2.1's preparation check applied: the pillarbox if it passes, else the
/// centre crop if it passes, else None (the plan stops).
pub fn fit_by_check(pc: &PrepChecks) -> Option<Fit> {
    let passes = |c: Option<&PrepCheck>| c.is_some_and(|c| c.whole >= WHOLE_MIN && c.median_area >= AREA_MIN);
    if passes(Some(&pc.pillarbox)) {
        Some(Fit::Pillarbox)
    } else if passes(pc.centre_crop.as_ref()) {
        Some(Fit::CentreCrop)
    } else {
        None
    }
}

/// RV.3's rule for C-3's measure from the oracle's development counts: the
/// alarm if it reaches three quarters of the falls scored (rounded up), else
/// the floor state if that does, else None (the plan stops).
pub fn measure_by_counts(c3: &C3Dev) -> Option<Measure> {
    if at_least(c3.oracle_alarm, c3.falls_scored, 3, 4) {
        Some(Measure::Alarm)
    } else if at_least(c3.oracle_floor_state, c3.falls_scored, 3, 4) {
        Some(Measure::FloorState)
    } else {
        None
    }
}

/// C-4's development check (RV.3): B0 alarms in at least half of the activity videos scored, rounded up.
pub fn c4_informative(c4: &C4Dev) -> bool {
    at_least(c4.b0_alarm, c4.videos_scored, 1, 2)
}

fn has_duplicates<T: Ord>(v: &[T]) -> bool {
    v.iter().collect::<BTreeSet<_>>().len() != v.len()
}

fn add(errs: &mut Vec<String>, rule: u8, msg: impl Display) {
    errs.push(format!("[rule {rule}] {msg}"));
}

/// RV.11's rules 2-8 on a file the schema accepts, each error tagged "[rule N]" (rule 1 is c1.py's).
fn rule_errors(d: &C1File) -> Vec<String> {
    let mut e = Vec::new();
    let it = &d.items;
    let vids: Vec<(&str, &str)> = it.excluded.videos.iter().map(|v| (v.subject.as_str(), v.activity_folder.as_str())).collect();
    if has_duplicates(&vids) {
        add(&mut e, 6, "an excluded video is listed twice");
    }
    let (falls, kneel) = (&it.falls.dev_videos, &it.kneeling.dev_videos);
    if has_duplicates(kneel) {
        add(&mut e, 6, "a kneeling video is listed twice");
    }
    if has_duplicates(falls) {
        add(&mut e, 6, "a fall video is listed twice");
    }
    if falls.iter().any(|f| kneel.contains(f)) {
        add(&mut e, 7, "a video is both a fall and kneeling");
    }
    for s in DEV {
        let of = |v: &[String]| v.iter().filter(|x| x.split('/').next() == Some(s)).count();
        let (nf, nk) = (of(falls), of(kneel));
        if (nf, nk) != (FALLS_PER_SUBJECT, KNEELING_PER_SUBJECT) {
            add(&mut e, 7, format!("{s} has {nf} fall videos and {nk} kneeling videos, not {FALLS_PER_SUBJECT} and {KNEELING_PER_SUBJECT}"));
        }
    }
    let Some(o) = &d.outcomes else { return e };
    if o.recorded <= it.recorded {
        add(&mut e, 2, "the outcomes are not recorded after the items");
    }
    if o.prep_check.centre_crop.is_none() != o.sources.prep_check.centre_crop.is_none() {
        add(&mut e, 8, "a centre-crop source is named if and only if the centre crop was checked");
    }
    match fit_by_check(&o.prep_check) {
        None => add(&mut e, 3, "neither fit passes the preparation check: no valid C1, the plan stops"),
        Some(want) if want != o.fit => add(&mut e, 3, format!("fit is {:?}, but the preparation check gives {:?}", o.fit.as_str(), want.as_str())),
        Some(_) => {}
    }
    let c3 = &o.c3_dev;
    if c3.oracle_alarm > c3.falls_scored || c3.oracle_floor_state > c3.falls_scored {
        add(&mut e, 6, "c3_dev counts more falls than it scores");
    }
    match measure_by_counts(c3) {
        None => add(&mut e, 4, "the oracle reaches neither measure on three quarters of the development falls: no valid C1, the plan stops"),
        Some(want) if want != o.c3_measure => add(&mut e, 4, format!("c3_measure is {:?}, but RV.3's rule gives {:?}", o.c3_measure.as_str(), want.as_str())),
        Some(_) => {}
    }
    let c4 = &o.c4_dev;
    if c4.b0_alarm > c4.videos_scored {
        add(&mut e, 6, "c4_dev counts more videos than it scores");
    } else if !c4_informative(c4) {
        add(&mut e, 5, "B0 alarms in fewer than half of the development activity videos: no valid C1, the plan stops");
    }
    e
}

/// The file read from its JSON, or every error, tagged "[schema]" or "[rule N]".
/// The rules run only on a file the schema accepts, as c1.py's `errors`.
pub fn check(doc: &serde_json::Value) -> Result<C1File, Vec<String>> {
    let d: C1File = serde_json::from_value(doc.clone()).map_err(|e| vec![format!("[schema] {e}")])?;
    let mut errs = schema_errors(&d);
    if errs.is_empty() {
        errs = rule_errors(&d);
    }
    if errs.is_empty() {
        Ok(d)
    } else {
        Err(errs)
    }
}

/// The tags of the rules the errors report: "schema", "rule 2" … "rule 8" (c1.py `rules_broken`).
pub fn rules_broken(errs: &[String]) -> BTreeSet<String> {
    errs.iter().filter_map(|e| e.strip_prefix('[').and_then(|r| r.split_once(']')).map(|(tag, _)| tag.to_string())).collect()
}

/// A valid C1 file, or a refusal. `complete`: the model arms need the
/// outcomes too; the oracle and B0 arms run with the items alone (RV.11).
pub fn load(path: &Path, complete: bool) -> Result<C1File, String> {
    let unreadable = |e: &dyn Display| format!("refused: {} is not a readable C1 file ({e})", path.display());
    let text = std::fs::read_to_string(path).map_err(|e| unreadable(&e))?;
    let doc: serde_json::Value = serde_json::from_str(&text).map_err(|e| unreadable(&e))?;
    let d = check(&doc).map_err(|errs| format!("refused: {} is not a valid C1 file (RV.11): {}", path.display(), errs.join("; ")))?;
    if complete && d.outcomes.is_none() {
        return Err(format!("refused: {} holds C1's items only; the model arms need its outcomes too (RV.11)", path.display()));
    }
    Ok(d)
}

/// A prepared set's prepared.json (RV.2.1), the fields its readers check.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct Prepared {
    pub dataset: Option<String>,
    pub c1_items_sha256: Option<String>,
    pub fit: Option<String>,
    #[serde(default)]
    pub subjects: Vec<String>,
    pub frames_sha256: Option<String>,
    pub index_sha256: Option<String>,
}

fn read_json<T: serde::de::DeserializeOwned>(p: &Path) -> Result<T, String> {
    let text = std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", p.display()))
}

/// A CAUCAFall set: its prepared.json names "CAUCAFall", or its index's first row carries "subject" (c1.py `is_caucafall`).
pub fn is_caucafall(set_dir: &Path) -> Result<bool, String> {
    let p = set_dir.join("prepared.json");
    if p.is_file() && read_json::<serde_json::Value>(&p)?.get("dataset").and_then(serde_json::Value::as_str) == Some("CAUCAFall") {
        return Ok(true);
    }
    let ix = set_dir.join("index.jsonl");
    if !ix.is_file() {
        return Ok(false);
    }
    let mut first = String::new();
    std::io::BufRead::read_line(&mut std::io::BufReader::new(std::fs::File::open(&ix).map_err(|e| format!("{}: {e}", ix.display()))?), &mut first)
        .map_err(|e| format!("{}: {e}", ix.display()))?;
    if first.trim().is_empty() {
        return Ok(false);
    }
    let row: serde_json::Value = serde_json::from_str(&first).map_err(|e| format!("{}: line 1: {e}", ix.display()))?;
    Ok(row.get("subject").is_some())
}

/// A prepared set is the development side's only when its prepared.json
/// names at least one subject and every one is a development subject
/// (`DEV`); any other set counts as the test side's (c1.py `development_side`).
pub fn development_side(prep: &Prepared) -> bool {
    !prep.subjects.is_empty() && prep.subjects.iter().all(|s| DEV.contains(&s.as_str()))
}

/// The set's index.jsonl and frames.u8 that are not the files its
/// prepared.json names (index_sha256, frames_sha256), each hashed as bytes,
/// nothing parsed. A file missing, or a sha256 not named, is unlike (c1.py
/// `files_unlike_prepared`, the same words).
pub fn files_unlike_prepared(set_dir: &Path, prep: &Prepared) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for (name, key, named) in [("index.jsonl", "index_sha256", &prep.index_sha256), ("frames.u8", "frames_sha256", &prep.frames_sha256)] {
        let p = set_dir.join(name);
        match named {
            None => out.push(format!("{name} (prepared.json names no {key})")),
            Some(_) if !p.is_file() => out.push(format!("{name} (missing)")),
            Some(n) => {
                let got = crate::cloud_file::sha256_hex(&std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?);
                if &got != n {
                    out.push(format!("{name} (sha256 {got}, prepared.json names {n})"));
                }
            }
        }
    }
    Ok(out)
}

/// C1 for a set (c1.py `for_set`): None for a set that is not CAUCAFall's;
/// for CAUCAFall's, the valid file whose items prepared it (and, once its
/// outcomes exist, whose fit prepared it) with the set's prepared.json, else a refusal.
///
/// On the test side (`development_side` false) the set must also be exactly
/// the files its prepared.json names, else a refusal before anything is read
/// or scored: every run on test subjects, the registered scoring run among
/// them. On the development side a difference is the reader's to record: a
/// probe carries prepared.json along with other frames (probes.py).
pub fn for_set(c1_path: Option<&Path>, set_dir: &Path, complete: bool) -> Result<Option<(C1File, Prepared)>, String> {
    if !is_caucafall(set_dir)? {
        return Ok(None);
    }
    let Some(c1_path) = c1_path else {
        return Err(format!("refused: {} is a CAUCAFall set: --c1 FILE (Amendment C1, RV.11) is required", set_dir.display()));
    };
    let doc = load(c1_path, complete)?;
    let p = set_dir.join("prepared.json");
    if !p.is_file() {
        return Err(format!("refused: {} has no prepared.json naming the C1 it was prepared with", set_dir.display()));
    }
    let prep: Prepared = read_json(&p)?;
    if prep.c1_items_sha256.as_deref() != Some(doc.items_sha256.as_str()) {
        return Err(format!("refused: {} was prepared with C1 items {:?}, not {}", set_dir.display(), prep.c1_items_sha256, doc.items_sha256));
    }
    if let Some(o) = &doc.outcomes {
        if prep.fit.as_deref() != Some(o.fit.as_str()) {
            return Err(format!("refused: {} was prepared with fit {:?}, C1 chose {:?}", set_dir.display(), prep.fit, o.fit.as_str()));
        }
    }
    if !development_side(&prep) {
        let unlike = files_unlike_prepared(set_dir, &prep)?;
        if !unlike.is_empty() {
            return Err(format!("refused: {} is a test-side set, and these are not the files its prepared.json names: {}", set_dir.display(), unlike.join("; ")));
        }
    }
    Ok(Some((doc, prep)))
}

/// The development rules' output (RV.11's second format), its keys DEV_RULES_KEYS.
pub fn dev_rules(items_sha256: &str, subjects: &[String], c3: C3Dev, c4: C4Dev) -> serde_json::Value {
    let values = [serde_json::json!(DEV_RULES_SCHEMA), serde_json::json!(items_sha256), serde_json::json!(subjects), serde_json::json!(c3), serde_json::json!(c4)];
    serde_json::Value::Object(DEV_RULES_KEYS.iter().map(|k| k.to_string()).zip(values).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn repo(rel: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..").join(rel)
    }

    fn examples() -> Value {
        serde_json::from_str(&std::fs::read_to_string(repo("tools/perception/realgap/c1_examples.json")).unwrap()).unwrap()
    }

    /// The valid example whose name holds `part`.
    fn valid_named<'a>(ex: &'a Value, part: &str) -> &'a Value {
        ex["valid"].as_array().unwrap().iter().find(|v| v["name"].as_str().unwrap().contains(part)).unwrap_or_else(|| panic!("no valid example named …{part}…"))
    }

    fn unescape(token: &str) -> String {
        token.replace("~1", "/").replace("~0", "~")
    }

    /// The parent of a pointer's target and the target's last token (RFC 6901).
    fn parent<'a>(doc: &'a mut Value, pointer: &str) -> (&'a mut Value, String) {
        let (up, last) = pointer.rsplit_once('/').unwrap();
        (doc.pointer_mut(up).unwrap_or_else(|| panic!("{pointer}: no parent")), unescape(last))
    }

    /// An example as a document, as c1.py's `expand` builds it: the base with
    /// its "set" pointers set, then its "remove" pointers removed.
    fn expand(base: &Value, example: &Value) -> Value {
        let mut doc = base.clone();
        for (pointer, value) in example.get("set").and_then(Value::as_object).into_iter().flatten() {
            match parent(&mut doc, pointer) {
                (Value::Array(a), k) => a[k.parse::<usize>().unwrap()] = value.clone(),
                (Value::Object(m), k) => {
                    m.insert(k, value.clone());
                }
                (other, _) => panic!("{pointer}: parent {other}"),
            }
        }
        for pointer in example.get("remove").and_then(Value::as_array).into_iter().flatten() {
            match parent(&mut doc, pointer.as_str().unwrap()) {
                (Value::Array(a), k) => {
                    a.remove(k.parse::<usize>().unwrap());
                }
                (Value::Object(m), k) => {
                    m.remove(&k);
                }
                (other, _) => panic!("{pointer}: parent {other}"),
            }
        }
        doc
    }

    fn broken(doc: &Value) -> BTreeSet<String> {
        check(doc).err().map(|e| rules_broken(&e)).unwrap_or_default()
    }

    /// c1_examples.json, as c1.py's `examples` checks it: every valid example
    /// accepted, every invalid one refused for exactly the rule it names, and
    /// the one marked python_only (rule 1, the items' hash) skipped by that mark.
    #[test]
    fn every_example_is_judged_by_the_rule_it_names() {
        let ex = examples();
        let base = &ex["base"];
        for v in ex["valid"].as_array().unwrap() {
            let doc = expand(base, v);
            let d = check(&doc).unwrap_or_else(|e| panic!("valid example {}: {e:?}", v["name"]));
            assert_eq!(d.outcomes.is_some(), v["complete"].as_bool().unwrap(), "{}", v["name"]);
        }
        let mut skipped = Vec::new();
        for v in ex["invalid"].as_array().unwrap() {
            if v.get("python_only").and_then(Value::as_bool) == Some(true) {
                skipped.push(v["rule"].as_str().unwrap().to_string());
                continue;
            }
            let want = BTreeSet::from([v["rule"].as_str().unwrap().to_string()]);
            assert_eq!(broken(&expand(base, v)), want, "invalid example {}", v["name"]);
        }
        assert_eq!(skipped, ["rule 1"], "the one python_only example breaks rule 1");
    }

    /// The schema's object nodes and the base document's values at them,
    /// walked together: (path, the node's schema, the value).
    fn objects<'a>(schema: &'a Value, doc: &'a Value, at: String, out: &mut Vec<(String, &'a Value, &'a Value)>) {
        if let Some(forms) = schema.get("oneOf").and_then(Value::as_array) {
            let is_object = |f: &&Value| f.get("type").and_then(Value::as_str) == Some("object");
            if let (Some(f), true) = (forms.iter().find(is_object), doc.is_object()) {
                objects(f, doc, at, out);
            }
            return;
        }
        if let (Some(props), Some(m)) = (schema.get("properties").and_then(Value::as_object), doc.as_object()) {
            out.push((at.clone(), schema, doc));
            for (k, s) in props {
                if let Some(v) = m.get(k) {
                    objects(s, v, format!("{at}/{k}"), out);
                }
            }
        }
        if let (Some(s), Some(a)) = (schema.get("items"), doc.as_array()) {
            for (i, v) in a.iter().enumerate() {
                objects(s, v, format!("{at}/{i}"), out);
            }
        }
    }

    /// The base document and the valid centre-crop example, so that every object the schema can hold is present.
    fn full_documents() -> Vec<Value> {
        let ex = examples();
        vec![ex["base"].clone(), expand(&ex["base"], valid_named(&ex, "centre crop"))]
    }

    fn schema_file() -> Value {
        serde_json::from_str(&std::fs::read_to_string(repo("tools/perception/realgap/c1_schema.json")).unwrap()).unwrap()
    }

    /// Read from c1_schema.json itself: at every object, each key the schema
    /// requires, left out, is refused as "schema", and an unknown key, added
    /// where the schema denies one, is refused as "schema".
    #[test]
    fn every_required_key_is_required_and_no_unknown_key_passes() {
        let schema = schema_file();
        let mut tried = 0;
        for doc in full_documents() {
            let mut nodes = Vec::new();
            objects(&schema, &doc, String::new(), &mut nodes);
            for (at, s, _) in &nodes {
                for k in s["required"].as_array().into_iter().flatten() {
                    let ptr = format!("{at}/{}", k.as_str().unwrap().replace('~', "~0").replace('/', "~1"));
                    let gone = expand(&doc, &json!({ "remove": [ptr] }));
                    assert_eq!(broken(&gone), BTreeSet::from(["schema".to_string()]), "{ptr} left out");
                    tried += 1;
                }
                if s["additionalProperties"] == json!(false) {
                    let extra = expand(&doc, &json!({ "set": { format!("{at}/not_in_the_schema"): 1 } }));
                    assert_eq!(broken(&extra), BTreeSet::from(["schema".to_string()]), "unknown key at {at:?}");
                    tried += 1;
                }
            }
        }
        assert!(tried > 60, "the walk reached {tried} keys only");
    }

    /// Read from c1_schema.json itself: every number with a bound, set just
    /// past it, is refused as "schema"; set at it, it passes the schema.
    #[test]
    fn every_bound_of_the_schema_refuses_a_value_past_it() {
        let schema = schema_file();
        let mut tried = 0;
        for doc in full_documents() {
            let mut nodes = Vec::new();
            objects(&schema, &doc, String::new(), &mut nodes);
            for (at, s, m) in &nodes {
                let mut leaves: Vec<(String, &Value, &Value)> = Vec::new();
                for (k, ks) in s["properties"].as_object().unwrap() {
                    match (ks.get("items"), &m[k.as_str()]) {
                        (Some(item), Value::Array(a)) if item.get("minimum").is_some() => {
                            leaves.extend(a.iter().enumerate().map(|(i, v)| (format!("{at}/{k}/{i}"), item, v)));
                        }
                        (_, v) => leaves.push((format!("{at}/{k}"), ks, v)),
                    }
                }
                for (ptr, ks, v) in leaves {
                    let integer = ks["type"] == "integer";
                    let step = if integer { 1.0 } else { 0.001 };
                    let num = |x: f64| if integer { json!(x as i64) } else { json!(x) };
                    let mut past = Vec::new();
                    if let Some(lo) = ks["minimum"].as_f64() {
                        past.push((num(lo - step), num(lo)));
                    }
                    if let Some(hi) = ks["maximum"].as_f64() {
                        past.push((num(hi + step), num(hi)));
                    }
                    if let Some(lo) = ks["exclusiveMinimum"].as_f64() {
                        past.push((num(lo), num(lo + step)));
                    }
                    if !v.is_number() {
                        continue;
                    }
                    for (bad, edge) in past {
                        let refused = expand(&doc, &json!({ "set": { ptr.clone(): bad } }));
                        assert!(broken(&refused).contains("schema"), "{ptr} = {bad} passes the schema");
                        let kept = expand(&doc, &json!({ "set": { ptr.clone(): edge } }));
                        assert!(!broken(&kept).contains("schema"), "{ptr} = {edge} is refused by the schema");
                        tried += 1;
                    }
                }
            }
        }
        assert!(tried >= 15, "the walk reached {tried} bounds only");
    }

    /// The schema's patterns, consts and lengths that serde cannot state.
    #[test]
    fn the_patterns_and_consts_refuse_what_the_schema_refuses() {
        let base = examples()["base"].clone();
        let schema_only = |changes: Value| assert_eq!(broken(&expand(&base, &changes)), BTreeSet::from(["schema".to_string()]), "{changes}");
        schema_only(json!({ "set": { "/schema": "vigil-realvideo-c1-v2" } }));
        schema_only(json!({ "set": { "/items/first_floor/from": "first_floor_box" } }));
        schema_only(json!({ "set": { "/items_sha256": "9BA0AD0161337E65F24A0FB20EF247C17B3B54B294EDFD7096073ABBBBDB91CE" } }));
        schema_only(json!({ "set": { "/outcomes/sources/dev_rules": "2222" } }));
        schema_only(json!({ "set": { "/outcomes/recorded": "2026-12-05 12:00Z" } }));
        schema_only(json!({ "set": { "/outcomes/recorded": "2026-12-05T12:00Z\n" } }));
        schema_only(json!({ "set": { "/items/falls/dev_videos/0": "subject-03/Fall back" } }));
        schema_only(json!({ "set": { "/items/falls/dev_videos/0": "subject-02/" } }));
        schema_only(json!({ "set": { "/items/label_map": {} } }));
        schema_only(json!({ "set": { "/items/excluded/onset_window_s": [0.5] } }));
        schema_only(json!({ "set": { "/items/excluded/videos/0/reason": "" } }));
        schema_only(json!({ "set": { "/items/time/k0": 5.0 } }));
        schema_only(json!({ "set": { "/outcomes/prep_check/pillarbox/boxes": 4000.0 } }));
        schema_only(json!({ "set": { "/outcomes/c3_dev/oracle_alarm": true } }));
        // An integer k0 passes (its stale items_sha256 is rule 1's, which c1.py alone checks).
        assert_eq!(check(&expand(&base, &json!({ "set": { "/items/time/k0": 5 } }))).map(|d| d.items.time.k0), Ok(K0::Frame(5)));
        assert_eq!(rules_broken(&check(&json!([])).unwrap_err()), BTreeSet::from(["schema".to_string()]));
    }

    /// The constants are c1.py's, read from its text.
    #[test]
    fn the_constants_are_c1_py_s() {
        let py = std::fs::read_to_string(repo("tools/perception/realgap/c1.py")).unwrap();
        let dev = DEV.iter().map(|s| format!("{s:?}")).collect::<Vec<_>>().join(", ");
        for line in [
            format!("WHOLE_MIN = {WHOLE_MIN}"),
            format!("AREA_MIN = {AREA_MIN}"),
            format!("DEV = ({dev})"),
            format!("if (nf, nk) != ({FALLS_PER_SUBJECT}, {KNEELING_PER_SUBJECT}):"),
        ] {
            assert!(py.lines().any(|l| l.trim() == line), "c1.py has no line {line:?}");
        }
        let schema = schema_file();
        let items = &schema["properties"]["items"]["properties"];
        assert_eq!(items["falls"]["properties"]["dev_videos"]["minItems"], json!(DEV.len() * FALLS_PER_SUBJECT));
        assert_eq!(items["kneeling"]["properties"]["dev_videos"]["maxItems"], json!(DEV.len() * KNEELING_PER_SUBJECT));
        assert_eq!(items["excluded"]["properties"]["videos"]["items"]["properties"]["subject"]["enum"], json!(DEV));
        assert_eq!(schema["properties"]["schema"]["const"], json!(SCHEMA));
    }

    /// The development rules' output is the format c1.py's `--sources` reads:
    /// its schema name and keys as c1.py's SOURCE_FORMATS pins them, its
    /// counts the outcomes' own keys (c1.py compares them as whole objects),
    /// and its subjects compared sorted with DEV.
    #[test]
    fn the_dev_rules_output_is_the_format_c1_py_reads() {
        let py = std::fs::read_to_string(repo("tools/perception/realgap/c1.py")).unwrap();
        let keys = DEV_RULES_KEYS.iter().map(|k| format!("{k:?}")).collect::<Vec<_>>().join(", ");
        let line = format!("\"dev_rules\": {{\"schema\": {DEV_RULES_SCHEMA:?}, \"keys\": ({keys})}},");
        assert!(py.lines().any(|l| l.trim() == line), "c1.py's SOURCE_FORMATS has no line {line}");
        for pinned in [
            "elif (src[\"c3_dev\"], src[\"c4_dev\"]) != (out[\"c3_dev\"], out[\"c4_dev\"]):",
            "if sorted(src[\"subjects\"]) != list(DEV):",
            "if src[\"c1_items_sha256\"] != doc[\"items_sha256\"]:",
        ] {
            assert!(py.lines().any(|l| l.trim() == pinned), "c1.py has no line {pinned}");
        }
        let subjects: Vec<String> = DEV.iter().map(|s| s.to_string()).collect();
        let c3 = C3Dev { falls_scored: 20, oracle_alarm: 16, oracle_floor_state: 18 };
        let c4 = C4Dev { videos_scored: 16, b0_alarm: 15 };
        let out = dev_rules(&"9".repeat(64), &subjects, c3, c4);
        let key_set = |v: &Value| v.as_object().unwrap().keys().cloned().collect::<BTreeSet<String>>();
        assert_eq!(key_set(&out), DEV_RULES_KEYS.iter().map(|k| k.to_string()).collect());
        assert_eq!(out["schema"], DEV_RULES_SCHEMA);
        let schema = schema_file();
        let outcome = &schema["properties"]["outcomes"]["oneOf"][1]["properties"];
        let required = |v: &Value| v["required"].as_array().unwrap().iter().map(|k| k.as_str().unwrap().to_string()).collect::<BTreeSet<String>>();
        assert_eq!(key_set(&out["c3_dev"]), required(&outcome["c3_dev"]));
        assert_eq!(key_set(&out["c4_dev"]), required(&outcome["c4_dev"]));
        // The counts read back as the outcomes' own objects.
        assert_eq!(serde_json::from_value::<C3Dev>(out["c3_dev"].clone()).unwrap(), c3);
        assert_eq!(serde_json::from_value::<C4Dev>(out["c4_dev"].clone()).unwrap(), c4);
    }

    /// A scratch folder of its own below the test run's temporary folder.
    fn scratch(name: &str) -> std::path::PathBuf {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("vigil-c1-{name}-{}-{nanos}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A CAUCAFall set is recognised by its prepared.json or by its rows; it
    /// needs a valid C1 whose items prepared it, and once the outcomes exist,
    /// whose fit prepared it; the model arms need the outcomes. A set that is
    /// not CAUCAFall's takes none.
    #[test]
    fn a_caucafall_set_needs_a_valid_c1_whose_items_prepared_it() {
        let ex = examples();
        let dir = scratch("for-set");
        let (complete, items) = (dir.join("c1.json"), dir.join("c1-items.json"));
        std::fs::write(&complete, ex["base"].to_string()).unwrap();
        std::fs::write(&items, expand(&ex["base"], valid_named(&ex, "items only")).to_string()).unwrap();
        let bad = dir.join("c1-bad.json");
        let rule2 = ex["invalid"].as_array().unwrap().iter().find(|v| v["rule"] == "rule 2").unwrap();
        std::fs::write(&bad, expand(&ex["base"], rule2).to_string()).unwrap();
        let sha = ex["base"]["items_sha256"].as_str().unwrap();
        let set = dir.join("set");
        std::fs::create_dir_all(&set).unwrap();
        std::fs::write(set.join("index.jsonl"), "{\"sequence\": \"fall-01\", \"frame\": 0, \"label\": -1}\n").unwrap();
        assert_eq!(for_set(None, &set, true), Ok(None), "UR Fall's rows: not CAUCAFall");
        std::fs::write(set.join("index.jsonl"), "{\"subject\": \"subject-02\"}\n").unwrap();
        assert!(for_set(Some(&complete), &set, true).unwrap_err().contains("no prepared.json"));
        let prepared = |v: Value| std::fs::write(set.join("prepared.json"), v.to_string()).unwrap();
        prepared(json!({ "dataset": "CAUCAFall", "c1_items_sha256": sha, "fit": "pillarbox", "subjects": ["subject-02"] }));
        assert!(for_set(None, &set, false).unwrap_err().contains("--c1 FILE"));
        assert!(for_set(Some(&bad), &set, false).unwrap_err().contains("[rule 2]"));
        assert!(for_set(Some(&items), &set, true).unwrap_err().contains("items only"));
        assert!(for_set(Some(&items), &set, false).unwrap().is_some());
        let (doc, prep) = for_set(Some(&complete), &set, true).unwrap().unwrap();
        assert_eq!((doc.items_sha256.as_str(), prep.subjects.as_slice()), (sha, ["subject-02".to_string()].as_slice()));
        prepared(json!({ "dataset": "CAUCAFall", "c1_items_sha256": sha, "fit": "centre-crop", "subjects": ["subject-02"] }));
        assert!(for_set(Some(&complete), &set, true).unwrap_err().contains("fit"));
        assert!(for_set(Some(&items), &set, false).is_ok(), "items only: the fit is not chosen yet");
        prepared(json!({ "dataset": "CAUCAFall", "c1_items_sha256": "0".repeat(64), "fit": "pillarbox", "subjects": ["subject-02"] }));
        assert!(for_set(Some(&complete), &set, true).unwrap_err().contains("prepared with C1 items"));
        // By prepared.json alone, whatever the rows.
        std::fs::write(set.join("index.jsonl"), "").unwrap();
        assert!(for_set(None, &set, false).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// On the test side every reader refuses, before anything is read, a set
    /// whose index.jsonl or frames.u8 is not the file prepared.json names, or
    /// that names none; a set naming no subjects, or both sides', counts as
    /// the test side. The development side records, it does not refuse. The
    /// words are c1.py's.
    #[test]
    fn a_test_side_set_must_be_the_files_its_prepared_json_names() {
        let ex = examples();
        let dir = scratch("test-side");
        let c1 = dir.join("c1.json");
        std::fs::write(&c1, ex["base"].to_string()).unwrap();
        let sha = ex["base"]["items_sha256"].as_str().unwrap();
        let set = dir.join("set");
        std::fs::create_dir_all(&set).unwrap();
        let (index, frames) = (b"{\"subject\": \"subject-01\"}\n".to_vec(), vec![0u8; 4]);
        std::fs::write(set.join("index.jsonl"), &index).unwrap();
        std::fs::write(set.join("frames.u8"), &frames).unwrap();
        let named = json!({ "index_sha256": crate::cloud_file::sha256_hex(&index), "frames_sha256": crate::cloud_file::sha256_hex(&frames) });
        let prepared = |subjects: Value, shas: &Value| {
            let mut p = json!({ "dataset": "CAUCAFall", "c1_items_sha256": sha, "fit": "pillarbox", "subjects": subjects });
            p.as_object_mut().unwrap().extend(shas.as_object().unwrap().clone());
            std::fs::write(set.join("prepared.json"), p.to_string()).unwrap();
        };
        prepared(json!(["subject-01"]), &named);
        assert!(for_set(Some(&c1), &set, true).unwrap().is_some());
        for (key, file) in [("index_sha256", "index.jsonl"), ("frames_sha256", "frames.u8")] {
            let mut wrong = named.clone();
            wrong[key] = json!("0".repeat(64));
            prepared(json!(["subject-01"]), &wrong);
            let e = for_set(Some(&c1), &set, true).unwrap_err();
            assert!(e.starts_with("refused:") && e.contains(&format!("{file} (sha256 {}, prepared.json names {})", named[key].as_str().unwrap(), "0".repeat(64))), "{e}");
            let mut none = named.clone();
            none.as_object_mut().unwrap().remove(key);
            prepared(json!(["subject-01"]), &none);
            assert!(for_set(Some(&c1), &set, true).unwrap_err().contains(&format!("{file} (prepared.json names no {key})")));
        }
        std::fs::write(set.join("frames.u8"), [0u8, 0, 0, 1]).unwrap();
        for subjects in [json!(["subject-01"]), json!([]), json!(["subject-02", "subject-03"])] {
            prepared(subjects.clone(), &named);
            assert!(for_set(Some(&c1), &set, true).unwrap_err().contains("is a test-side set, and these are not the files its prepared.json names: frames.u8 (sha256 "), "{subjects}");
        }
        prepared(json!(["subject-02"]), &named);
        assert!(for_set(Some(&c1), &set, true).unwrap().is_some(), "the development side: recorded by the reader, not refused");
        // The words are c1.py's, so a refusal reads the same from either reader.
        let py = std::fs::read_to_string(format!("{}/../../../tools/perception/realgap/c1.py", env!("CARGO_MANIFEST_DIR"))).unwrap();
        for words in ["(prepared.json names no {key})", "(sha256 {got}, prepared.json names {named})", "is a test-side set, and these are not the files its prepared.json names: "] {
            assert!(py.contains(words), "{words}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_rules_helpers_round_up() {
        assert_eq!(measure_by_counts(&C3Dev { falls_scored: 19, oracle_alarm: 14, oracle_floor_state: 15 }), Some(Measure::FloorState));
        assert_eq!(measure_by_counts(&C3Dev { falls_scored: 20, oracle_alarm: 15, oracle_floor_state: 0 }), Some(Measure::Alarm));
        assert_eq!(measure_by_counts(&C3Dev { falls_scored: 20, oracle_alarm: 10, oracle_floor_state: 14 }), None);
        assert!(c4_informative(&C4Dev { videos_scored: 15, b0_alarm: 8 }));
        assert!(!c4_informative(&C4Dev { videos_scored: 15, b0_alarm: 7 }));
        let pc = |p: f64, c: Option<f64>| PrepChecks {
            pillarbox: PrepCheck { boxes: 1, whole: 1.0, median_area: p },
            centre_crop: c.map(|a| PrepCheck { boxes: 1, whole: 1.0, median_area: a }),
        };
        assert_eq!(fit_by_check(&pc(0.01, None)), Some(Fit::Pillarbox));
        assert_eq!(fit_by_check(&pc(0.009, Some(0.02))), Some(Fit::CentreCrop));
        assert_eq!(fit_by_check(&pc(0.009, None)), None);
    }
}
