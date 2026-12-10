//! One entry of a generated folder's `manifest.json`: what made a file, from
//! which code and inputs, its sha256, and, for a site copy that is a reduction
//! of the run's full file (an apartment recording's keyframes, a perception
//! file's quantisation), how it was reduced and the steps it keeps. vigil-wing
//! (output.rs) writes them; every reader (the day assembler, the website, the
//! checks) reads them through this type.
//!
//! Every entry is stamped (ledger N-29): with the commit its run's code is
//! at, or, for a draft run (`vigil_wing_record --draft`, a run that
//! publishes nothing), `"draft": true` and no commit. An entry with neither,
//! or both, is no entry (`read_site_entry`).
//!
//! A commissioning run (`vigil_wing_record --commissioning`) lists the aid
//! places its room nodes ran without their calibration. Such a run is
//! recorded to measure the calibration again, never published, and neither
//! is a draft run: `publish_refusal_for` is the one rule every publishing
//! path applies. A reader that cannot call it (tools/fixtures/fixtures.py)
//! tests its port against the rule's examples, `commissioning_refusal_cases`,
//! which the contract's tests write beside the TS bindings
//! (commissioningRefusalCases.json; tools/contract/ts_sync.py --check).

use crate::DesignValue;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use ts_rs::TS;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SiteFileEntry {
    /// sha256 of the file's JSON (the content, however it is stored).
    pub sha256: String,
    #[ts(type = "number")]
    pub json_bytes: u64,
    /// Size of the gzip copy on the site, for a site entry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "number")]
    pub bytes: Option<u64>,
    /// For a reduced site copy: the sha256 of the run's full JSON it was made from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub source_sha256: Option<String>,
    /// For a run-folder entry with a reduced site copy: that copy's sha256.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub site_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub reduction: Option<Reduction>,
    pub generator: String,
    pub command: String,
    /// The commit the run's code is at, a full id from the run's stamp (vigil-provenance
    /// `stamp`), never asked of git. Absent for a draft run's file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub commit: Option<String>,
    /// A draft run's file (`vigil_wing_record --draft`, a run that publishes nothing): it
    /// records no commit and is never published (`publish_refusal`). Absent for every stamped
    /// run's file, so a stamped entry's bytes are what they were before the field.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(optional, as = "Option<bool>")]
    pub draft: bool,
    /// Input file → its sha256 (models and their sidecars).
    pub inputs: BTreeMap<String, String>,
    /// A commissioning run's aid places without their calibration, per
    /// apartment: the run is not publishable (`commissioning_refusal`).
    /// Absent for every other run.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<UncalibratedAidPlace>>")]
    pub uncalibrated_aid_places: Vec<UncalibratedAidPlace>,
    /// The renderer that made the run's camera images, "cpu" or "gpu"
    /// (vigil-optics' backend), so a GPU run's files can be told from a CPU
    /// run's. Absent for a file whose writer rendered nothing (vigil-day's
    /// day file: its night's recording names its own) and in manifests
    /// written before it was recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub render_backend: Option<String>,
}

impl SiteFileEntry {
    /// Why the file may not be published (None: it may), by `publish_refusal_for`.
    pub fn publish_refusal(&self) -> Option<String> {
        publish_refusal_for(self.commit.as_deref(), self.draft, &self.uncalibrated_aid_places)
    }

    /// Why the entry has no stamp (None: a commit, or `"draft": true` and none), by
    /// `stamp_problem`.
    pub fn stamp_problem(&self) -> Option<&'static str> {
        stamp_problem(self.commit.as_deref(), self.draft)
    }
}

/// What a draft run's file is refused for publishing with: it records no commit, so nothing
/// names the code that made it. tools/fixtures/fixtures.py's port is held to it through its
/// example (`commissioning_refusal_cases`).
pub const DRAFT_REFUSAL: &str = "draft run: it records no commit; not publishable";

/// Why an entry with this commit and draft flag has no stamp (None: it has one, a commit or
/// `"draft": true` with none): neither, or both. No reader takes such an entry
/// (`read_site_entry`).
pub fn stamp_problem(commit: Option<&str>, draft: bool) -> Option<&'static str> {
    match (commit, draft) {
        (Some(_), false) | (None, true) => None,
        (None, false) => Some("no commit and no \"draft\": true (a stamped run records its commit, a draft run \"draft\": true)"),
        (Some(_), true) => Some("a commit and \"draft\": true (a draft run records no commit)"),
    }
}

/// The one rule every path that publishes a run's files applies (None: they may be
/// published), for a file stamped with `commit` or `draft` whose run left these aid places
/// uncalibrated: a stamp that is none (`stamp_problem`), then a draft run's
/// (`DRAFT_REFUSAL`), then a commissioning run's (`commissioning_refusal`). A writer that
/// holds a run's stamp before its entries exist (vigil-wing output.rs `update_manifest`)
/// calls it with that stamp.
pub fn publish_refusal_for(commit: Option<&str>, draft: bool, uncalibrated: &[UncalibratedAidPlace]) -> Option<String> {
    if let Some(why) = stamp_problem(commit, draft) {
        return Some(why.into());
    }
    if draft {
        return Some(DRAFT_REFUSAL.into());
    }
    commissioning_refusal(uncalibrated)
}

/// One manifest entry as the contract reads it: a `SiteFileEntry`, with a stamp. Err:
/// serde's message, or the stamp's problem (`stamp_problem`).
pub fn read_site_entry(v: &serde_json::Value) -> Result<SiteFileEntry, String> {
    let entry: SiteFileEntry = serde_json::from_value(v.clone()).map_err(|e| e.to_string())?;
    match entry.stamp_problem() {
        Some(why) => Err(why.into()),
        None => Ok(entry),
    }
}

/// Every entry of a generated folder's manifest.json (`{ about, files: {
/// name: entry } }`, vigil-wing output.rs `update_manifest`), each read as a
/// `SiteFileEntry` with a stamp (`read_site_entry`). Err: not JSON, no `files`
/// object, or the first entry that does not read, by name, with its reason.
/// The tools that cannot call it run it as `vigil_manifest_check`
/// (tools/fixtures/fixtures.py).
pub fn read_site_manifest(json: &[u8]) -> Result<BTreeMap<String, SiteFileEntry>, String> {
    let doc: serde_json::Value = serde_json::from_slice(json).map_err(|e| format!("not JSON: {e}"))?;
    let files = doc.get("files").and_then(|f| f.as_object()).ok_or("no files object")?;
    files
        .iter()
        .map(|(name, v)| match read_site_entry(v) {
            Ok(entry) => Ok((name.clone(), entry)),
            Err(e) => Err(format!("files.{name}: {e}")),
        })
        .collect()
}

/// An aid place a commissioning run's room node ran without its place's
/// calibration (perception/walker_place_bounds.json, vigil-world
/// `place_bounds`). There the room node states the table's elsewhere bound
/// and corrects nothing (vigil-perception `RoomContext::corrected_aid`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct UncalibratedAidPlace {
    pub apartment_id: String,
    /// The place's name: the layout's for a place without a row, the
    /// table row's for a dropped row.
    pub place: String,
    /// Where it lies on the apartment's floor plan, m.
    pub at: [f32; 2],
    pub reason: UncalibratedReason,
}

/// Why an aid place runs uncalibrated.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum UncalibratedReason {
    /// One of the layout's aid places, and the table has no row for it.
    #[serde(rename = "place moved: no row")]
    NoRow,
    /// A row of the table whose place is no longer one of the layout's aid
    /// places. It is dropped, so it never applies to a place near it.
    #[serde(rename = "row dropped: place no longer an aid place")]
    RowDropped,
}

impl UncalibratedReason {
    /// The reason as the manifest writes it.
    pub fn text(self) -> &'static str {
        match self {
            UncalibratedReason::NoRow => "place moved: no row",
            UncalibratedReason::RowDropped => "row dropped: place no longer an aid place",
        }
    }
}

/// Why a run with these uncalibrated aid places may not be published (None:
/// it has none). The night check prints it, and every path that publishes
/// a run's files refuses with it.
pub fn commissioning_refusal(places: &[UncalibratedAidPlace]) -> Option<String> {
    if places.is_empty() {
        return None;
    }
    // One clause per place and reason, with the apartments it holds in.
    let mut groups: Vec<(&UncalibratedAidPlace, Vec<&str>)> = Vec::new();
    for p in places {
        match groups.iter_mut().find(|(g, _)| g.place == p.place && g.at == p.at && g.reason == p.reason) {
            Some((_, apts)) => apts.push(&p.apartment_id),
            None => groups.push((p, vec![&p.apartment_id])),
        }
    }
    let clauses: Vec<String> = groups
        .iter()
        .map(|(p, apts)| format!("{} at ({:.3}, {:.3}) m in {} ({})", p.place, p.at[0], p.at[1], apts.join(", "), p.reason.text()))
        .collect();
    Some(format!("commissioning run: uncalibrated aid places {}; not publishable", clauses.join(" and ")))
}

/// One manifest entry, as a manifest holds it, and what the publishing
/// paths make of it: read as the contract reads it (`read_site_entry`),
/// then `publish_refusal`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommissioningRefusalCase {
    /// What the entry is.
    pub name: String,
    /// The entry's JSON, as a run folder's manifest.json holds it.
    pub entry: serde_json::Value,
    /// Whether the contract reads it (`read_site_entry`). One it does not
    /// read is refused as well: no reader takes it.
    pub readable: bool,
    /// The refusal (`publish_refusal_for`); None: publishable, or unreadable.
    pub refusal: Option<String>,
}

/// The rule's examples, for the readers that cannot call it: a normal
/// entry, one from before the field, an empty list, one place, two places,
/// one place in two apartments (one clause), coordinates that round at the
/// third decimal (1.2345 is above its decimal in f32, 0.0625 a tie), a null
/// field; then the stamp: a draft run's entry, a draft commissioning run's
/// (refused as a draft first), `"draft": false` beside a commit, and entries
/// with neither a commit nor `"draft": true`, or both. The entries are
/// serialised as `update_manifest` writes them (through `serde_json::Value`,
/// which widens an f32 to its f64 digits); the rounding case also as
/// serde_json prints the entry itself (an f32's shortest digits, 1.2345,
/// which only an f32 reader rounds up).
pub fn commissioning_refusal_cases() -> Vec<CommissioningRefusalCase> {
    let parking = "the walker's parking place";
    let place = |apt: &str, name: &str, at: [f32; 2], reason| UncalibratedAidPlace {
        apartment_id: apt.into(),
        place: name.into(),
        at,
        reason,
    };
    let site_entry = |places: Vec<UncalibratedAidPlace>| {
        let flag = if places.is_empty() { "" } else { " --commissioning" };
        let command = format!("vigil_wing_record --date 2026-11-11 --out-dir code/target/regen/home{flag}");
        SiteFileEntry {
            sha256: "ab".repeat(32),
            json_bytes: 10,
            bytes: None,
            source_sha256: None,
            site_sha256: Some("cd".repeat(32)),
            reduction: None,
            generator: "vigil-wing 0.1.0".into(),
            command,
            commit: Some("0".repeat(40)),
            draft: false,
            inputs: BTreeMap::from([("perception/models/vigilnet_int8.onnx".into(), "ef".repeat(32))]),
            uncalibrated_aid_places: places,
            render_backend: None,
        }
    };
    let written = |places| serde_json::to_value(site_entry(places)).expect("an entry serialises");
    let draft = |places: Vec<UncalibratedAidPlace>| {
        let mut e = site_entry(places);
        (e.commit, e.draft) = (None, true);
        e.command.push_str(" --draft");
        serde_json::to_value(e).expect("an entry serialises")
    };
    let printed = |places| {
        let text = serde_json::to_string(&site_entry(places)).expect("an entry serialises");
        serde_json::from_str::<serde_json::Value>(&text).expect("valid JSON")
    };
    let rounding = || vec![place("apt-3", "the bedside place", [1.2345, 0.0625], UncalibratedReason::NoRow)];
    let raw = |field: &str| {
        let json = format!(r#"{{"sha256":"ab","jsonBytes":10,"generator":"g","command":"c","commit":"x","inputs":{{}}{field}}}"#);
        serde_json::from_str::<serde_json::Value>(&json).expect("valid JSON")
    };
    let unstamped = || {
        let json = r#"{"sha256":"ab","jsonBytes":10,"generator":"g","command":"c","inputs":{}}"#;
        serde_json::from_str::<serde_json::Value>(json).expect("valid JSON")
    };
    let cases = [
        ("a normal run's entry: no uncalibratedAidPlaces", written(vec![])),
        ("an entry from before the field", raw("")),
        ("an empty uncalibratedAidPlaces list", raw(r#","uncalibratedAidPlaces":[]"#)),
        ("one uncalibrated place", written(vec![place("apt-1", parking, [2.95, 1.15], UncalibratedReason::NoRow)])),
        (
            "two uncalibrated places",
            written(vec![
                place("apt-1", parking, [2.95, 1.15], UncalibratedReason::NoRow),
                place("apt-1", parking, [2.85, 1.15], UncalibratedReason::RowDropped),
            ]),
        ),
        (
            "one place in two apartments: one clause",
            written(vec![
                place("apt-1", parking, [2.95, 1.15], UncalibratedReason::NoRow),
                place("apt-2", parking, [2.95, 1.15], UncalibratedReason::NoRow),
            ]),
        ),
        ("coordinates that round at the third decimal", written(rounding())),
        ("the same, as serde_json prints the entry (an f32's shortest digits)", printed(rounding())),
        ("uncalibratedAidPlaces null: not an entry", raw(r#","uncalibratedAidPlaces":null"#)),
        ("a draft run's entry: \"draft\": true and no commit", draft(vec![])),
        (
            "a draft commissioning run's entry: refused as a draft first",
            draft(vec![place("apt-1", parking, [2.95, 1.15], UncalibratedReason::NoRow)]),
        ),
        ("\"draft\": false beside a commit: a stamped run's entry", raw(r#","draft":false"#)),
        ("neither a commit nor \"draft\": true: not an entry", unstamped()),
        ("a commit and \"draft\": true: not an entry", raw(r#","draft":true"#)),
    ];
    cases
        .into_iter()
        .map(|(name, entry)| {
            let read = read_site_entry(&entry);
            CommissioningRefusalCase {
                name: name.into(),
                readable: read.is_ok(),
                refusal: read.ok().and_then(|e| e.publish_refusal()),
                entry,
            }
        })
        .collect()
}

/// How a site copy was made from the run's full file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Reduction {
    /// What reduced it ("keyframes: …", "quantised: …").
    pub method: String,
    /// Frames in the site copy and in the full file.
    pub frames: u32,
    pub source_frames: u32,
    /// Every tolerance or quantisation step it keeps (all design values).
    pub steps: Vec<DesignValue>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ProvenanceKind;

    #[test]
    fn a_site_entry_round_trips_and_older_entries_without_a_reduction_still_load() {
        let entry = SiteFileEntry {
            sha256: "ab".into(),
            json_bytes: 10,
            bytes: Some(4),
            source_sha256: Some("cd".into()),
            site_sha256: None,
            reduction: Some(Reduction {
                method: "keyframes".into(),
                frames: 3,
                source_frames: 12,
                steps: vec![DesignValue {
                    name: "position_m".into(),
                    value: 0.01,
                    unit: "m".into(),
                    kind: ProvenanceKind::Design,
                    note: "keyframe tolerance".into(),
                }],
            }),
            generator: "vigil-wing".into(),
            command: "vigil_wing_record".into(),
            commit: Some("x".into()),
            draft: false,
            inputs: BTreeMap::new(),
            uncalibrated_aid_places: Vec::new(),
            render_backend: Some("cpu".into()),
        };
        let json = serde_json::to_string(&entry).unwrap();
        assert!(json.contains("\"sourceSha256\"") && !json.contains("siteSha256"));
        // A run with every aid place calibrated: no field, publishable.
        assert!(!json.contains("uncalibratedAidPlaces") && entry.publish_refusal().is_none());
        assert!(json.contains("\"renderBackend\":\"cpu\""), "{json}");
        // A stamped entry: its commit, and no draft field.
        assert!(json.contains("\"commit\":\"x\"") && !json.contains("draft"), "{json}");
        assert_eq!(serde_json::from_str::<SiteFileEntry>(&json).unwrap(), entry);
        let old = r#"{"sha256":"ab","jsonBytes":10,"generator":"g","command":"c","commit":"x","inputs":{}}"#;
        let old = serde_json::from_str::<SiteFileEntry>(old).unwrap();
        assert!(old.reduction.is_none() && old.uncalibrated_aid_places.is_empty() && old.render_backend.is_none());
        let unrendered = serde_json::to_string(&SiteFileEntry { render_backend: None, ..entry }).unwrap();
        assert!(!unrendered.contains("renderBackend"), "{unrendered}");
    }

    /// A commissioning run's entry lists its uncalibrated aid places with the
    /// reasons as written, round-trips, and is refused for publishing with
    /// one clause per place and reason, naming the apartments.
    #[test]
    fn a_commissioning_entry_lists_its_uncalibrated_places_and_is_not_publishable() {
        let place = |apt: &str, at: [f32; 2], reason| UncalibratedAidPlace {
            apartment_id: apt.into(),
            place: "the walker's parking place".into(),
            at,
            reason,
        };
        let places = vec![
            place("apt-1", [2.95, 1.15], UncalibratedReason::NoRow),
            place("apt-1", [2.85, 1.15], UncalibratedReason::RowDropped),
            place("apt-2", [2.95, 1.15], UncalibratedReason::NoRow),
            place("apt-2", [2.85, 1.15], UncalibratedReason::RowDropped),
        ];
        let entry = SiteFileEntry {
            sha256: "ab".into(),
            json_bytes: 10,
            bytes: None,
            source_sha256: None,
            site_sha256: None,
            reduction: None,
            generator: "vigil-wing".into(),
            command: "vigil_wing_record --commissioning".into(),
            commit: Some("x".into()),
            draft: false,
            inputs: BTreeMap::new(),
            uncalibrated_aid_places: places.clone(),
            render_backend: None,
        };
        let v = serde_json::to_value(&entry).unwrap();
        assert_eq!(v["uncalibratedAidPlaces"][0]["apartmentId"], "apt-1");
        assert_eq!(v["uncalibratedAidPlaces"][0]["reason"], "place moved: no row");
        assert_eq!(v["uncalibratedAidPlaces"][1]["reason"], "row dropped: place no longer an aid place");
        assert_eq!(serde_json::from_value::<SiteFileEntry>(v).unwrap(), entry);
        for r in [UncalibratedReason::NoRow, UncalibratedReason::RowDropped] {
            assert_eq!(serde_json::to_value(r).unwrap(), r.text());
        }
        assert_eq!(
            entry.publish_refusal().as_deref(),
            Some(
                "commissioning run: uncalibrated aid places the walker's parking place at (2.950, 1.150) m in apt-1, apt-2 \
                 (place moved: no row) and the walker's parking place at (2.850, 1.150) m in apt-1, apt-2 (row dropped: \
                 place no longer an aid place); not publishable"
            )
        );
        assert_eq!(commissioning_refusal(&[]), None);
    }

    /// The examples' verdicts by hand: what every other reader's port of the
    /// rule must give them.
    #[test]
    fn the_commissioning_cases_by_hand() {
        let got: Vec<(bool, Option<String>)> =
            commissioning_refusal_cases().into_iter().map(|c| (c.readable, c.refusal)).collect();
        let refused = |s: &str| (true, Some(format!("commissioning run: uncalibrated aid places {s}; not publishable")));
        let parking = |at: &str, apts: &str, why: &str| format!("the walker's parking place at {at} m in {apts} ({why})");
        let (no_row, dropped) = ("place moved: no row", "row dropped: place no longer an aid place");
        let expect = vec![
            (true, None),
            (true, None),
            (true, None),
            refused(&parking("(2.950, 1.150)", "apt-1", no_row)),
            refused(&format!("{} and {}", parking("(2.950, 1.150)", "apt-1", no_row), parking("(2.850, 1.150)", "apt-1", dropped))),
            refused(&parking("(2.950, 1.150)", "apt-1, apt-2", no_row)),
            refused("the bedside place at (1.235, 0.062) m in apt-3 (place moved: no row)"),
            refused("the bedside place at (1.235, 0.062) m in apt-3 (place moved: no row)"),
            (false, None),
            (true, Some(DRAFT_REFUSAL.into())),
            (true, Some(DRAFT_REFUSAL.into())),
            (true, None),
            (false, None),
            (false, None),
        ];
        assert_eq!(got, expect);
    }

    /// A draft run's entry is exactly `"draft": true` and no commit, round-trips, and is never
    /// published; `"draft": false` is never written. An entry with neither a commit nor a draft,
    /// or both, is no entry, and the publishing rule refuses it too (for a reader that reads it
    /// with serde alone: the day assembler's `RunManifest::entry`).
    #[test]
    fn a_draft_entry_is_draft_true_and_no_commit_and_is_never_published() {
        let stamped = SiteFileEntry {
            sha256: "ab".into(),
            json_bytes: 10,
            bytes: None,
            source_sha256: None,
            site_sha256: None,
            reduction: None,
            generator: "vigil-wing".into(),
            command: "vigil_wing_record --draft".into(),
            commit: Some("0".repeat(40)),
            draft: false,
            inputs: BTreeMap::new(),
            uncalibrated_aid_places: Vec::new(),
            render_backend: Some("cpu".into()),
        };
        let draft = SiteFileEntry { commit: None, draft: true, ..stamped.clone() };
        let v = serde_json::to_value(&draft).unwrap();
        assert_eq!(v["draft"], true);
        assert!(v.get("commit").is_none(), "{v}");
        assert_eq!(serde_json::from_value::<SiteFileEntry>(v.clone()).unwrap(), draft);
        assert_eq!(read_site_entry(&v).unwrap(), draft);
        assert_eq!(draft.publish_refusal().as_deref(), Some(DRAFT_REFUSAL));
        assert_eq!(stamped.publish_refusal(), None);
        assert!(serde_json::to_value(&stamped).unwrap().get("draft").is_none());

        let neither = serde_json::to_value(SiteFileEntry { commit: None, ..stamped.clone() }).unwrap();
        let both = serde_json::to_value(SiteFileEntry { draft: true, ..stamped.clone() }).unwrap();
        for (v, why) in [(neither, "no commit and no \"draft\": true"), (both, "a commit and \"draft\": true")] {
            assert!(read_site_entry(&v).unwrap_err().starts_with(why), "{v}");
            let doc = serde_json::to_vec(&serde_json::json!({ "files": { "a.json": v } })).unwrap();
            assert!(read_site_manifest(&doc).unwrap_err().starts_with(&format!("files.a.json: {why}")));
            let entry: SiteFileEntry = serde_json::from_value(v).unwrap();
            assert!(entry.publish_refusal().is_some_and(|r| r.starts_with(why)));
        }
    }

    /// A manifest reads when every entry is a stamped `SiteFileEntry`; otherwise
    /// the first entry that is not is named, with its reason. Each of the
    /// rule's examples reads exactly when it is marked readable.
    #[test]
    fn a_manifest_reads_only_when_every_entry_does() {
        let ok = br#"{"about":"a","files":{"a.json":{"sha256":"ab","jsonBytes":10,"generator":"g","command":"c","commit":"x","inputs":{}}}}"#;
        assert_eq!(read_site_manifest(ok).unwrap().len(), 1);
        let no_inputs = br#"{"files":{"a.json":{"sha256":"ab","jsonBytes":10,"generator":"g","command":"c","commit":"x"}}}"#;
        assert_eq!(read_site_manifest(no_inputs).unwrap_err(), "files.a.json: missing field `inputs`");
        assert_eq!(read_site_manifest(br#"{"entries":{}}"#).unwrap_err(), "no files object");
        assert!(read_site_manifest(b"{").unwrap_err().starts_with("not JSON: "));
        for c in commissioning_refusal_cases() {
            let doc = serde_json::to_vec(&serde_json::json!({ "files": { "a.json": c.entry } })).unwrap();
            assert_eq!(read_site_manifest(&doc).is_ok(), c.readable, "{}", c.name);
        }
    }

    /// The examples for the readers that cannot call the rule
    /// (tools/fixtures/test_fixtures.py), next to the TS bindings, written by
    /// the same `cargo test` that writes them.
    #[test]
    fn write_the_commissioning_cases_for_the_other_readers() {
        let Ok(dir) = std::env::var("TS_RS_EXPORT_DIR") else {
            panic!("TS_RS_EXPORT_DIR is set by code/.cargo/config.toml");
        };
        let path = std::path::Path::new(&dir).join("commissioningRefusalCases.json");
        let json = serde_json::to_string_pretty(&commissioning_refusal_cases()).unwrap() + "\n";
        std::fs::write(&path, json).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    }
}
