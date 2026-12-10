//! A committed recording reads and writes back byte for byte, so a contract
//! field added with a default that is skipped when default (as
//! `PersonFrame::duvet`) changes no recording the site or the renderers hold.

use std::path::PathBuf;
use vigil_contract::{fixtures, DuvetCover, Recording};

/// The committed world recordings on HEAD, repository-relative: the fixtures (the QNX HIL's
/// input, the earlier showcase night that was the site's night_bed_exit.json, and apartment 1's
/// full home night) and the site's copies of the home night's apartments. day.json, the wing
/// file and the perception files are other documents.
fn committed_recordings() -> Vec<String> {
    let mut names = vec![fixtures::HIL_INPUT.to_string(), fixtures::APARTMENT_NIGHT.to_string()];
    let site = fixtures::path(env!("CARGO_MANIFEST_DIR"), "web/public/recordings");
    let mut apartments: Vec<String> = std::fs::read_dir(&site)
        .unwrap_or_else(|e| panic!("{}: {e}", site.display()))
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("wing_night_apt-") && n.ends_with(".json.gz") && !n.contains("_perception"))
        .map(|n| format!("web/public/recordings/{n}"))
        .collect();
    assert!(!apartments.is_empty(), "{}: no apartment recordings", site.display());
    apartments.sort();
    names.extend(apartments);
    names
}

/// A committed recording's JSON (plain or gzip, through the one fixtures reader).
fn recording_text(name: &str) -> String {
    let path: PathBuf = fixtures::path(env!("CARGO_MANIFEST_DIR"), name);
    String::from_utf8(fixtures::read_json_bytes(&path).unwrap_or_else(|e| panic!("{e}"))).expect("UTF-8 JSON")
}

fn first_difference(a: &[u8], b: &[u8]) -> Option<String> {
    if a == b {
        return None;
    }
    let at = a.iter().zip(b).position(|(x, y)| x != y).unwrap_or(a.len().min(b.len()));
    let show = |s: &[u8]| String::from_utf8_lossy(&s[at.saturating_sub(80)..(at + 80).min(s.len())]).into_owned();
    Some(format!("differs at byte {at} (lengths {} vs {}):\nexpected …{}…\nwritten  …{}…", a.len(), b.len(), show(a), show(b)))
}

/// The duvet field adds no byte to any recording: every committed recording
/// reads with `duvet` Auto, and Auto is never written, so the serialisation
/// with the field is the serialisation without it. And under this contract a
/// recording, once written, reads and writes back byte for byte (a fixed
/// point). (The committed files themselves predate fields other patches added
/// and always write, `breathAbdomenM` and `lidarMountXM`; they are not this
/// field's to keep and regenerate with the recordings.)
#[test]
fn the_duvet_field_adds_no_byte_to_any_recording_and_recordings_round_trip() {
    for name in committed_recordings() {
        let rec: Recording = serde_json::from_str(&recording_text(&name)).unwrap();
        assert!(rec.frames.iter().any(|f| !f.people.is_empty()), "{name}: has people");
        assert!(rec.frames.iter().flat_map(|f| &f.people).all(|p| p.duvet == DuvetCover::Auto), "{name}: reads as Auto");
        let written = serde_json::to_string(&rec).unwrap();
        assert!(!written.contains("\"duvet\""), "{name}: an Auto duvet is never written");
        let again = serde_json::to_string(&serde_json::from_str::<Recording>(&written).unwrap()).unwrap();
        if let Some(d) = first_difference(written.as_bytes(), again.as_bytes()) {
            panic!("{name}: not a fixed point: {d}");
        }
    }
}

/// The wing overview's door field adds no byte to the committed wing
/// recording: a file without door state (every wing file written before
/// door leaves) writes no `doors` key, one with it keeps it, and the write
/// is a fixed point.
#[test]
fn the_wing_doors_add_no_byte_to_the_committed_wing_recording() {
    let name = "web/public/recordings/wing_night.json.gz";
    let text = recording_text(name);
    let wing: vigil_contract::WingRecording = serde_json::from_str(&text).unwrap();
    assert!(!wing.frames.is_empty(), "{name}: has frames");
    let written = serde_json::to_string(&wing).unwrap();
    assert_eq!(written.contains("\"doors\""), text.contains("\"doors\""), "{name}: doors written only where read");
    let again = serde_json::to_string(&serde_json::from_str::<vigil_contract::WingRecording>(&written).unwrap()).unwrap();
    if let Some(d) = first_difference(written.as_bytes(), again.as_bytes()) {
        panic!("{name}: not a fixed point: {d}");
    }
}

#[test]
fn an_auto_duvet_is_not_written_and_a_set_one_is() {
    let text = recording_text(fixtures::HIL_INPUT);
    let rec: Recording = serde_json::from_str(&text).unwrap();
    let p = rec.frames.iter().flat_map(|f| f.people.iter()).next().expect("a person").clone();
    assert_eq!(p.duvet, DuvetCover::Auto, "a recording without the field reads as Auto");
    assert!(!serde_json::to_string(&p).unwrap().contains("\"duvet\""), "Auto is never written");
    let mut covered = p.clone();
    covered.duvet = DuvetCover::Shoulders;
    let s = serde_json::to_string(&covered).unwrap();
    assert!(s.contains("\"duvet\":\"Shoulders\""), "{s}");
    let read: vigil_contract::PersonFrame = serde_json::from_str(&s).unwrap();
    assert_eq!(read.duvet, DuvetCover::Shoulders);
}
