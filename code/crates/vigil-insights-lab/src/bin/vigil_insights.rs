//! Room-node insights on recorded product outputs, scored against the truth.
//!
//!   vigil_insights episode --recording R.json --perception P.json --night YYYY-MM-DD --out FILE [--model M.json]
//!       Replay one apartment run (its perception frames, ceiling-radar
//!       estimates and events) through the room node's insights; write the
//!       epochs, night summary, timeline, status cards and the score against
//!       the run's truth, with the sha256 of every input.
//!   vigil_insights nights --out DIR [--model M.json] [--apartments A,B] LOG.json...
//!       Night logs (HomeNightLog with each room node's `insights` report): per night
//!       the score against the truth; per resident the behaviour summary and
//!       the care-plan suggestions as they would have appeared.
//!   vigil_insights movement --out FILE [--apartments A,B] LOG.json...
//!       How often in-bed epochs move while truly asleep and truly awake
//!       (camera, radar Motion), with Wilson 95 % intervals: whether movement
//!       can tell sleep from wake on these nights (crate::movement).
//!   vigil_insights fit --id ID --out M.json [--apartments A,B] LOG.json...
//!       Fit the sleep model on these (validation) night logs only; writes
//!       M.json (a bare SleepModel) and M.json.provenance.json (command,
//!       commit, inputs, the model's sha256). Refuses an uncommitted tree,
//!       and nights whose movement does not separate sleep from wake.
//!   vigil_insights --check
//!       Self-test on synthetic nights (writes nothing).

use serde::Serialize;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use vigil_contract::{
    ActivityEpoch, AlarmEpisode, BehaviourSummary, FallRisk, HomeNightLog, InputDigest, NightSummary, PerceptionRecording, Provenance,
    ProvenanceKind, Recording, RiskSuggestion,
};
use vigil_insights::behaviour::{self, BehaviourConfig};
use vigil_insights::clock::NightWindow;
use vigil_insights::night::{self, NightConfig, NightMeta};
use vigil_insights::risk::{self, RiskConfig};
use vigil_insights::SleepModel;
use vigil_insights_lab::episode::{self, Replay};
use vigil_insights_lab::fit::{self, NightSamples};
use vigil_insights_lab::movement;
use vigil_insights_lab::nights::{self as nscore, NightScore, Totals};
use vigil_insights_lab::truth::{self, NightTruth};
use vigil_insights_lab::read_with_digest;

const GENERATOR: &str = concat!("vigil_insights ", env!("CARGO_PKG_VERSION"));

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

/// Positional arguments (not flags or flag values).
fn positional(args: &[String]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut i = 1;
    while i < args.len() {
        if args[i].starts_with("--") {
            i += 2;
        } else {
            out.push(PathBuf::from(&args[i]));
            i += 1;
        }
    }
    out
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<(T, InputDigest), String> {
    let (bytes, d) = read_with_digest(path)?;
    let v = serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok((v, d))
}

fn write_json<T: Serialize>(path: &Path, v: &T) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let bytes = serde_json::to_vec_pretty(v).map_err(|e| e.to_string())?;
    std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    println!("wrote {}", path.display());
    Ok(())
}

/// The node's epochs with each epoch's sleep flag from `model` (the same
/// `SleepModel::score` the room node runs).
fn with_model(model: &SleepModel, epochs: &[ActivityEpoch]) -> Vec<ActivityEpoch> {
    let asleep = model.score(&vigil_insights::epoch::features_of(epochs));
    epochs.iter().zip(asleep).map(|(e, a)| ActivityEpoch { asleep: Some(a), ..e.clone() }).collect()
}

fn load_model(args: &[String], inputs: &mut Vec<InputDigest>) -> Result<Option<SleepModel>, String> {
    match arg(args, "--model") {
        Some(p) => {
            let (m, d): (SleepModel, _) = read_json(Path::new(&p))?;
            m.validate()?;
            inputs.push(d);
            Ok(Some(m))
        }
        None => Ok(None),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct EpisodeFile {
    generator: String,
    provenance: Provenance,
    epochs: Vec<ActivityEpoch>,
    summary: NightSummary,
    timeline: vigil_contract::SleepTimeline,
    status_cards: Vec<vigil_contract::ResidentStatusCard>,
    /// The room node's alarm episodes as the recording carries them (vigil_care::episode), unchanged.
    episodes: Vec<AlarmEpisode>,
    score: episode::EpisodeScore,
    score_provenance: Provenance,
}

fn cmd_episode(args: &[String]) -> Result<(), String> {
    let rec_path = arg(args, "--recording").ok_or("--recording")?;
    let per_path = arg(args, "--perception").ok_or("--perception")?;
    let night = arg(args, "--night").ok_or("--night (date of the night's evening)")?;
    let out = PathBuf::from(arg(args, "--out").ok_or("--out")?);
    let (rec, d_rec): (Recording, _) = read_json(Path::new(&rec_path))?;
    let (per, d_per): (PerceptionRecording, _) = read_json(Path::new(&per_path))?;
    let mut inputs = vec![d_per.clone(), d_rec.clone()];
    let model = load_model(args, &mut inputs)?;
    let notes = vec![
        "Product inputs: the perception frames and the ceiling radar's breathing estimates of the recording; the alarm episodes are the room node's own records, carried unchanged."
            .into(),
        "Staff acknowledge/arrive/resolve times in those episodes come from the simulated carers' staff model [D timings].".into(),
        if model.is_none() { "No fitted sleep model: sleep is not scored.".into() } else { String::new() },
    ]
    .into_iter()
    .filter(|s: &String| !s.is_empty())
    .collect();
    let (report, cards) = episode::replay(&rec, &per, Replay { night: &night, model, inputs: inputs.clone(), notes })?;
    let score = episode::score(&rec, &report)?;
    let provenance = report.summary.provenance.clone();
    write_json(
        &out,
        &EpisodeFile {
            generator: GENERATOR.into(),
            provenance,
            epochs: report.epochs,
            summary: report.summary,
            timeline: report.timeline,
            status_cards: cards,
            episodes: rec.episodes.clone(),
            score,
            score_provenance: Provenance {
                kind: ProvenanceKind::Truth,
                method: format!("{GENERATOR} episode score"),
                inputs,
                notes: vec!["Compared with the recording's 10 Hz true states and positions (scoring only).".into()],
            },
        },
    )
}

/// One apartment-night from a night log.
struct LogNight {
    night: String,
    /// The window the room node analysed (its summary's), which its epochs tile.
    window: NightWindow,
    apartment_id: String,
    resident_id: String,
    epochs: Vec<ActivityEpoch>,
    truth: NightTruth,
    clock0_s: f64,
    duration_s: f64,
    digest: InputDigest,
}

/// `--apartments apt-1,apt-2`: only these apartments' nights (None: all).
fn apartments(args: &[String]) -> Option<Vec<String>> {
    arg(args, "--apartments").map(|s| s.split(',').map(|a| a.trim().to_string()).filter(|a| !a.is_empty()).collect())
}

/// The nights of every log, of the apartments in `only` (None: all). Every
/// apartment named in `only` must appear in the logs.
fn read_logs(paths: &[PathBuf], only: Option<&[String]>) -> Result<Vec<LogNight>, String> {
    let mut out = Vec::new();
    for p in paths {
        let (log, d): (HomeNightLog, _) = read_json(p)?;
        for a in log.apartments {
            if only.is_some_and(|o| !o.contains(&a.apartment_id)) {
                continue;
            }
            // The room node's own report (its live InsightsFinish reply); never recomputed here.
            let report = a.insights.ok_or(format!(
                "{}: {} has no room-node insights report (ApartmentNightLog.insights)",
                p.display(),
                a.apartment_id
            ))?;
            let window = NightWindow {
                start_s: report.summary.window_start_s as f64,
                end_s: report.summary.window_end_s as f64,
            };
            if report.epochs.len() != window.epochs() {
                return Err(format!(
                    "{}: {}: {} epochs do not tile its window {}..{} ({} epochs)",
                    p.display(),
                    a.apartment_id,
                    report.epochs.len(),
                    window.start_s,
                    window.end_s,
                    window.epochs()
                ));
            }
            out.push(LogNight {
                night: format!("{}-n{:02}", log.run_id, log.night),
                window,
                apartment_id: a.apartment_id,
                resident_id: a.resident_id,
                epochs: report.epochs,
                truth: a.truth,
                clock0_s: episode::night_clock(log.start_clock_s as f64),
                duration_s: log.duration_s as f64,
                digest: d.clone(),
            });
        }
    }
    if let Some(o) = only {
        if let Some(missing) = o.iter().find(|a| !out.iter().any(|l| &l.apartment_id == *a)) {
            return Err(format!("--apartments: {missing} is in none of the logs"));
        }
    }
    Ok(out)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct NightsFile {
    generator: String,
    nights_scored: u32,
    scores: Vec<NightScore>,
    totals: Totals,
    behaviour: Vec<BehaviourSummary>,
    /// Suggestions as they would have appeared after each night (none decided).
    suggestions: Vec<RiskSuggestion>,
    provenance: Provenance,
    /// The command, the code's commit (and whether the tree was dirty) and the inputs' sha256s.
    source: SourceRecord,
}

/// Where a generated file came from (vigil-vitals-lab's shared record).
type SourceRecord = vigil_vitals_lab::provenance::Provenance;

fn source_record(command: &str, inputs: &[InputDigest]) -> SourceRecord {
    let files = inputs
        .iter()
        .map(|d| vigil_vitals_lab::provenance::InputFile { path: d.name.clone(), sha256: d.sha256.clone() })
        .collect();
    SourceRecord::here(&format!("{GENERATOR} {command}"), files)
}

/// The sleep model's own record, written beside the model file
/// (`<model>.provenance.json`); the model file itself stays a bare
/// `SleepModel`, as the room node and the home engine read it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ModelRecord {
    model_file: String,
    model_sha256: String,
    samples: u32,
    awake_samples: u32,
    in_sample_agreement: f64,
    source: SourceRecord,
}

fn cmd_nights(args: &[String]) -> Result<(), String> {
    let out = PathBuf::from(arg(args, "--out").ok_or("--out")?);
    let only = apartments(args);
    let mut logs = read_logs(&positional(args), only.as_deref())?;
    if logs.is_empty() {
        return Err("give night logs".into());
    }
    let mut inputs: Vec<InputDigest> = logs.iter().map(|l| l.digest.clone()).collect();
    inputs.dedup_by(|a, b| a.sha256 == b.sha256);
    let mut notes = vec![format!(
        "{} apartment-nights{}.",
        logs.len(),
        only.as_ref().map_or(String::new(), |o| format!(" of {}", o.join(", ")))
    )];
    if let Some(m) = load_model(args, &mut inputs)? {
        // Lab evaluation of a frozen model on nights its room nodes ran
        // without one; nights the nodes scored themselves are never re-scored.
        if logs.iter().any(|l| l.epochs.iter().any(|e| e.asleep.is_some())) {
            return Err("these nights were scored by their room nodes; give no --model".into());
        }
        for l in &mut logs {
            l.epochs = with_model(&m, &l.epochs);
        }
        notes.push(format!(
            "Sleep scored here by the frozen model {} (the room node's own SleepModel code) on the node's epochs; \
             the nodes ran without a model on these nights.",
            m.id
        ));
    }
    let cfg = NightConfig::default();
    let provenance = Provenance {
        kind: ProvenanceKind::MeasuredInSim,
        method: format!("{GENERATOR} nights"),
        inputs: inputs.clone(),
        notes,
    };
    let scores: Vec<NightScore> = logs
        .iter()
        .map(|l| nscore::score_night(&l.night, &l.resident_id, &l.epochs, &l.truth, l.window, l.clock0_s, l.duration_s, &cfg))
        .collect();
    let mut residents: Vec<&str> = logs.iter().map(|l| l.resident_id.as_str()).collect();
    residents.sort();
    residents.dedup();
    let mut behaviour_out = Vec::new();
    let mut suggestions = Vec::new();
    for r in residents {
        let summaries: Vec<NightSummary> = logs
            .iter()
            .filter(|l| l.resident_id == r)
            .map(|l| {
                let meta = NightMeta { resident_id: r.into(), apartment_id: l.apartment_id.clone(), night: l.night.clone(), window: l.window };
                night::summarise(&meta, &l.epochs, &cfg, provenance.clone(), Vec::new())
            })
            .collect();
        behaviour_out.push(behaviour::summarise(r, &summaries, &BehaviourConfig::default(), provenance.clone()));
        let mut history: Vec<RiskSuggestion> = Vec::new();
        for k in 1..=summaries.len() {
            if let Some(s) = risk::suggest(
                r,
                FallRisk::Low,
                &summaries[..k],
                &history,
                &RiskConfig::default(),
                &BehaviourConfig::default(),
                provenance.clone(),
            ) {
                history.push(s);
            }
        }
        suggestions.extend(history);
    }
    let totals = nscore::totals(&scores);
    write_json(
        &out.join("insights_nights.json"),
        &NightsFile {
            generator: GENERATOR.into(),
            nights_scored: scores.len() as u32,
            scores,
            totals,
            behaviour: behaviour_out,
            suggestions,
            source: source_record("nights", &provenance.inputs),
            provenance,
        },
    )
}

/// The true asleep flag of every epoch of every night (scoring and fitting only).
fn truths_of(logs: &[LogNight]) -> Vec<Vec<bool>> {
    logs.iter()
        .map(|l| {
            truth::epochs(l.window, l.clock0_s, l.duration_s, &l.truth.states, &l.truth.asleep, &l.truth.in_apartment, 1.0)
                .asleep
        })
        .collect()
}

fn breakdown_of(logs: &[LogNight], truths: &[Vec<bool>]) -> movement::Breakdown {
    let nights: Vec<movement::NightEpochs> =
        logs.iter().zip(truths).map(|(l, t)| movement::NightEpochs { epochs: &l.epochs, truth_asleep: t }).collect();
    movement::breakdown(&nights)
}

fn print_breakdown(b: &movement::Breakdown) {
    let line = |name: &str, c: &movement::ClassMovement| {
        println!(
            "  {name}: {} in-bed epochs; camera movement {:.1} % [{:.1}, {:.1}]; radar Motion {:.1} % [{:.1}, {:.1}]",
            c.epochs,
            100.0 * c.camera.rate,
            100.0 * c.camera.lo95,
            100.0 * c.camera.hi95,
            100.0 * c.radar.rate,
            100.0 * c.radar.lo95,
            100.0 * c.radar.hi95
        )
    };
    line("asleep", &b.asleep);
    line("awake ", &b.awake);
    println!("  camera movement separates sleep from wake: {}", if b.separable { "yes" } else { "no" });
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MovementFile {
    generator: String,
    apartment_nights: Vec<String>,
    breakdown: movement::Breakdown,
    source: SourceRecord,
}

fn cmd_movement(args: &[String]) -> Result<(), String> {
    let out = PathBuf::from(arg(args, "--out").ok_or("--out")?);
    let logs = read_logs(&positional(args), apartments(args).as_deref())?;
    if logs.is_empty() {
        return Err("give night logs".into());
    }
    let b = breakdown_of(&logs, &truths_of(&logs));
    print_breakdown(&b);
    let mut inputs: Vec<InputDigest> = logs.iter().map(|l| l.digest.clone()).collect();
    inputs.dedup_by(|a, b| a.sha256 == b.sha256);
    write_json(
        &out,
        &MovementFile {
            generator: GENERATOR.into(),
            apartment_nights: logs.iter().map(|l| format!("{} {}", l.night, l.apartment_id)).collect(),
            breakdown: b,
            source: source_record("movement", &inputs),
        },
    )
}

fn cmd_fit(args: &[String]) -> Result<(), String> {
    let id = arg(args, "--id").ok_or("--id")?;
    let out = PathBuf::from(arg(args, "--out").ok_or("--out")?);
    let only = apartments(args);
    let logs = read_logs(&positional(args), only.as_deref())?;
    if logs.is_empty() {
        return Err("give night logs".into());
    }
    let truths = truths_of(&logs);
    // No sleep model is fitted on nights whose movement cannot tell sleep from wake [D].
    let b = breakdown_of(&logs, &truths);
    print_breakdown(&b);
    if !b.separable {
        return Err(format!(
            "refusing to fit: awake in-bed epochs move no more often than asleep ones here (camera movement awake {:.1} % [{:.1}, {:.1}], asleep {:.1} % [{:.1}, {:.1}])",
            100.0 * b.awake.camera.rate,
            100.0 * b.awake.camera.lo95,
            100.0 * b.awake.camera.hi95,
            100.0 * b.asleep.camera.rate,
            100.0 * b.asleep.camera.lo95,
            100.0 * b.asleep.camera.hi95
        ));
    }
    let samples: Vec<NightSamples> = logs
        .iter()
        .zip(&truths)
        .map(|(l, t)| NightSamples { id: format!("{} {}", l.night, l.apartment_id), epochs: &l.epochs, truth_asleep: t })
        .collect();
    let fitted_on: Vec<String> =
        logs.iter().map(|l| format!("{} {} {}", l.digest.sha256, l.night, l.apartment_id)).collect();
    let mut inputs: Vec<InputDigest> = logs.iter().map(|l| l.digest.clone()).collect();
    inputs.dedup_by(|a, b| a.sha256 == b.sha256);
    // A frozen model must name the code it came from [D].
    let source = source_record("fit", &inputs);
    match (&source.commit, source.dirty) {
        (Some(_), Some(false)) => {}
        _ => {
            return Err(format!(
                "refusing to freeze a model from an unknown or uncommitted tree (commit {:?}, dirty {:?}); run from a clean checkout",
                source.commit, source.dirty
            ))
        }
    }
    let m = fit::fit(&id, &samples, 4, 2, fitted_on)?;
    println!(
        "fitted {} on {} apartment-nights ({} in-bed epochs: {} asleep, {} awake): in-sample agreement {:.3}",
        m.id, logs.len(), m.samples, m.samples - m.awake_samples, m.awake_samples, m.validation_accuracy
    );
    write_json(&out, &m)?;
    let (_, model_digest) = read_with_digest(&out)?;
    let record = ModelRecord {
        model_file: out.display().to_string(),
        model_sha256: model_digest.sha256,
        samples: m.samples,
        awake_samples: m.awake_samples,
        in_sample_agreement: m.validation_accuracy,
        source,
    };
    let mut side = out.clone().into_os_string();
    side.push(".provenance.json");
    write_json(Path::new(&side), &record)
}

fn check() -> Result<(), String> {
    // A synthetic night through the whole chain: epochs -> fit -> scored
    // summary -> behaviour -> suggestions, and the JSON round trip.
    use vigil_contract::EpochPlace;
    use vigil_insights_lab::truth::{FlagChange, StateChange};
    use vigil_core::state::PersonState as S;
    let w = NightWindow { start_s: 0.0, end_s: 4.0 * 3600.0 };
    let truth = NightTruth {
        states: vec![
            StateChange { t: 0.0, state: S::LyingInBed },
            StateChange { t: 7200.0, state: S::InBathroom },
            StateChange { t: 7500.0, state: S::LyingInBed },
            StateChange { t: 14_000.0, state: S::Standing },
        ],
        asleep: vec![
            FlagChange { t: 900.0, on: true },
            FlagChange { t: 7200.0, on: false },
            FlagChange { t: 8100.0, on: true },
            FlagChange { t: 13_800.0, on: false },
        ],
        in_apartment: vec![],
        reference_alerts: vec![],
        aid_deliveries: vec![],
        pendant_presses: vec![],
    };
    let t = truth::epochs(w, 0.0, w.end_s, &truth.states, &truth.asleep, &truth.in_apartment, 1.0);
    let epochs: Vec<ActivityEpoch> = (0..w.epochs())
        .map(|i| ActivityEpoch {
            start_s: (i * 30) as f32,
            place: t.place[i],
            frames: 150,
            movement: if t.asleep[i] { 0 } else { 9 },
            carer: false,
            breathing_bpm: Some(14.0),
            asleep: None,
            walked_m: 0.0,
            walking_s: 0.0,
            aid_walking_s: 0.0,
            sit_to_stand: 0,
            radar_motion: 0,
        })
        .collect();
    let m = fit::fit("check", &[NightSamples { id: "c".into(), epochs: &epochs, truth_asleep: &t.asleep }], 4, 2, vec![])?;
    if m.validation_accuracy < 0.9 {
        return Err(format!("fit agreement {}", m.validation_accuracy));
    }
    let scored = with_model(&m, &epochs);
    let cfg = NightConfig { min_sleep_s: 1800.0, ..NightConfig::default() };
    let s = nscore::score_night("c", "r", &scored, &truth, w, 0.0, w.end_s, &cfg);
    if s.sleep_agreement.unwrap_or(0.0) < 0.9 || s.bathroom_matched != 1 {
        return Err(format!("night score {s:?}"));
    }
    let prov = Provenance { kind: ProvenanceKind::MeasuredInSim, method: "check".into(), inputs: vec![], notes: vec![] };
    let meta = NightMeta { resident_id: "r".into(), apartment_id: "a".into(), night: "c".into(), window: w };
    let summary = night::summarise(&meta, &scored, &cfg, prov.clone(), Vec::new());
    if summary.bathroom_visits != 1 || summary.sleep_onset_s.is_none() {
        return Err(format!("summary {summary:?}"));
    }
    let json = serde_json::to_string(&summary).map_err(|e| e.to_string())?;
    let back: NightSummary = serde_json::from_str(&json).map_err(|e| e.to_string())?;
    if back != summary {
        return Err("summary JSON round trip".into());
    }
    if !scored.iter().any(|e| e.place == EpochPlace::InBathroom) {
        return Err("no bathroom epoch".into());
    }
    println!("check: OK (fit agreement {:.3}, night agreement {:.3})", m.validation_accuracy, s.sleep_agreement.unwrap());
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let r = match args.first().map(String::as_str) {
        Some("episode") => cmd_episode(&args),
        Some("nights") => cmd_nights(&args),
        Some("fit") => cmd_fit(&args),
        Some("movement") => cmd_movement(&args),
        Some("--check") => check(),
        _ => Err("usage: vigil_insights (episode | nights | movement | fit | --check) ... (see the file's doc comment)".into()),
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("vigil_insights: {e}");
            ExitCode::FAILURE
        }
    }
}
