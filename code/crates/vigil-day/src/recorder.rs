//! The day file: metadata, physics notes, the episode list, JSON output,
//! and where the file came from (its meta and its record in the folder's
//! manifest.json, audit A-22).

use crate::assemble::sha256_hex;
use crate::episode::{self, Episode};
use crate::provenance::Provenance as Made;
use crate::timeline::DAY_S;
use vigil_contract::{
    DayMeta, EpisodeRef, InputDigest, Provenance, ProvenanceKind, SiteFileEntry, CONTRACT_VERSION,
};

/// What each part of the day file actually is (shown on the Day page as chips).
pub fn physics_notes() -> Vec<String> {
    [
        "Alarms: real product code. Every resident's per-second states go through the product's vigil-care rules (0.5 s debounce, night window 21:00-07:00, walking-aid rules per resident). Their alerts and alarms are kept; state-change Info events are left out of the day file.",
        "Breathing: real product code on radar signal physics. A 40 s window every 20 minutes of in-bed sleep: the vigil-sim A121 model (two-way carrier phase, radar-loop-gain SNR, 20 mm lens beam, the room's floor and wall mirrors, thermal noise) feeds the product's vigil-radar pipeline. The truth is the simulator's exact mean rate over the pipeline's 20 s analysis window. Sleeping rates are a seeded 11-18 bpm that swings slowly over the 90-minute sleep cycle and a longer drift; the resident lies supine at the bed's reference position under a duvet (two-way loss 0.5).",
        "Daily routine: a seeded behaviour model. Care-home routines (night sleep with awakenings and toilet trips, morning care around 07:30, medication 08:00 and 20:00, meals 08:15, 12:30 and 18:00, chair time, a nap, family visits, TV, bed 21:30-22:30) at 1 s resolution. Timings are design choices.",
        "Walking: times from A* routes on the apartment floor plan (vigil-nav) at each resident's walking speed (0.30-0.60 m/s); distance is walking time x speed.",
        "Resident 1's night window: apartment 1's recording of the home run (vigil-wing at 10 Hz: sensor physics, scripted people, camera perception in the loop) is read from its file and spliced in: its true states, events, breathing samples and robot modes, shifted onto the day clock, so the day, the Twin and the wing agree for resident 1.",
        "Robot outside the episode: a schedule (charging, two companion rounds, night mode); drive times are A* path lengths at the 0.6 m/s room speed limit.",
        "Sleep summaries cover 21:00-07:00 from this day's evening and early morning: the simulated day stands for a repeating day.",
        "Perception: outside resident 1's night window the day's alarm rules receive the behaviour model's true states; inside it, what the room node's camera perception reported.",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/// The day's meta as the simulation knows it: no commit and no provenance
/// (the binary stamps both, `stamp`, so `simulate` never calls git).
pub fn meta(seed: u64) -> DayMeta {
    DayMeta {
        provenance: None,
        contract_version: CONTRACT_VERSION,
        id: "rosewood_day".into(),
        title: "A day with Vigil".into(),
        day_label: "Simulated day 1".into(),
        date: None,
        start_clock_s: 0.0,
        end_clock_s: DAY_S as f32,
        generator: generator(seed),
        commit: None,
        physics_notes: physics_notes(),
    }
}

fn generator(seed: u64) -> String {
    format!("vigil-day {} (seed {seed})", env!("CARGO_PKG_VERSION"))
}

/// Record in the day's meta where it came from (audit A-22): the commit of
/// the checkout that ran, and the command and the sha256 of every file it
/// read, resident 1's night (the home run's recording) first.
pub fn stamp(meta: &mut DayMeta, made: &Made, seed: u64) {
    meta.commit = Some(made.commit.clone());
    meta.provenance = Some(Provenance {
        // The day's routine is the behaviour model's script; the night window is
        // measured in the simulation (the note says which part is which).
        kind: ProvenanceKind::Scripted,
        method: format!("{}: {}", generator(seed), made.command),
        inputs: made.inputs.iter().map(|(name, sha256)| InputDigest { name: name.clone(), sha256: sha256.clone() }).collect(),
        notes: vec![
            "Outside resident 1's night window the day is vigil-day's seeded behaviour model; the product's alarm rules and breathing pipeline run on it.".into(),
            "Resident 1's night window is apartment 1's recording of the home run (the input above): a 10 Hz simulation (sensor physics, scripted people) with the room node's camera perception in the loop, measured in the simulation.".into(),
            "Input sha256s are of the files' bytes (a .gz file's gzip, which vigil-wing writes deterministically).".into(),
        ],
    });
}

/// The day file's record in its folder's manifest.json (vigil-contract
/// `SiteFileEntry`): the sha256 of its JSON, what made it, from which commit
/// and inputs. `json` is the file's bytes (plain JSON, no site copy).
pub fn manifest_entry(json: &[u8], made: &Made) -> SiteFileEntry {
    SiteFileEntry {
        sha256: sha256_hex(json),
        json_bytes: json.len() as u64,
        bytes: None,
        source_sha256: None,
        site_sha256: None,
        reduction: None,
        generator: format!("vigil-day {}", env!("CARGO_PKG_VERSION")),
        command: made.command.clone(),
        commit: Some(made.commit.clone()),
        draft: false,
        inputs: made.inputs.iter().cloned().collect(),
        uncalibrated_aid_places: made.uncalibrated_aid_places.clone(),
        render_backend: made.render_backend.clone(),
    }
}

pub fn episode_ref(ep: &Episode) -> EpisodeRef {
    EpisodeRef {
        id: ep.recording.meta.id.clone(),
        title: ep.recording.meta.title.clone(),
        resident_id: episode::RESIDENT_ID.into(),
        start_clock_s: ep.start_s as f32,
        duration_s: ep.duration_s as f32,
        file: episode::FILE.into(),
        summary: ep.recording.meta.description.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made() -> Made {
        Made {
            command: "vigil_day --out web/public/recordings/day.json".into(),
            commit: "0123456789abcdef0123456789abcdef01234567".into(),
            inputs: vec![("web/public/recordings/wing_night_apt-1.json.gz".into(), "ab".repeat(32))],
            uncalibrated_aid_places: Vec::new(),
            render_backend: None,
        }
    }

    /// The day's meta names its commit and resident 1's night by sha256, and
    /// reads back through the contract; a meta from before has neither.
    #[test]
    fn the_stamped_meta_names_the_commit_and_the_night() {
        let mut m = meta(20261111);
        assert_eq!((&m.commit, &m.provenance), (&None, &None), "simulate stamps nothing");
        let old = serde_json::to_value(&m).unwrap();
        assert!(old.get("commit").is_none() && old.get("provenance").is_none(), "an unstamped meta writes neither");
        stamp(&mut m, &made(), 20261111);
        assert_eq!(m.commit.as_deref(), Some("0123456789abcdef0123456789abcdef01234567"));
        let p = m.provenance.as_ref().unwrap();
        assert_eq!(p.kind, ProvenanceKind::Scripted);
        assert_eq!(
            p.method,
            format!("vigil-day {} (seed 20261111): vigil_day --out web/public/recordings/day.json", env!("CARGO_PKG_VERSION"))
        );
        assert_eq!(
            p.inputs,
            [InputDigest { name: "web/public/recordings/wing_night_apt-1.json.gz".into(), sha256: "ab".repeat(32) }]
        );
        assert!(p.notes.iter().any(|n| n.contains("camera perception in the loop")));
        let json = serde_json::to_string(&m).unwrap();
        assert!(json.contains("\"commit\":\"0123456789abcdef0123456789abcdef01234567\""));
        assert_eq!(serde_json::from_str::<DayMeta>(&json).unwrap(), m);
        // A file written before A-22 still reads.
        assert_eq!(serde_json::from_value::<DayMeta>(old).unwrap(), meta(20261111));
    }

    /// The manifest record is what tools/provenance's check reads: the sha256
    /// of the file's JSON, the command, the commit and the inputs.
    #[test]
    fn the_manifest_record_is_the_files_own() {
        let e = manifest_entry(b"{}", &made());
        assert_eq!(e.sha256, "44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a");
        assert_eq!((e.json_bytes, e.bytes, &e.reduction), (2, None, &None));
        assert_eq!(e.generator, format!("vigil-day {}", env!("CARGO_PKG_VERSION")));
        assert_eq!((e.command.as_str(), e.commit.as_deref()), (made().command.as_str(), Some(made().commit.as_str())));
        assert_eq!(e.inputs.get("web/public/recordings/wing_night_apt-1.json.gz"), Some(&"ab".repeat(32)));
    }
}
