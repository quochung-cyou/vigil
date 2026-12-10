//! Replay a recorded apartment run through the room node's insights and
//! score them against the run's truth.
//!
//! In: the apartment recording (the ceiling radar's
//! breathing estimates are product outputs; its 10 Hz frames are the truth)
//! and its perception recording (the room node's camera output, 5 Hz). The
//! product side reads only the perception frames and the ceiling radar's
//! estimates, in time order, exactly as the ceiling node
//! receives them; the truth is used only by `score`.

use crate::truth::{self, StateChange};
use serde::Serialize;
use vigil_contract::{
    BreathingSample, EpochPlace, InputDigest, PerceptionRecording, Recording,
};
use vigil_core::state::{BreathingFlag, PersonState, Role};
use vigil_insights::clock::NightWindow;
use vigil_insights::epoch::EpochConfig;
use vigil_insights::night::{NightConfig, NightMeta};
use vigil_insights::{NightReport, NodeInsights, NodeSetup, SleepModel};

/// Night clock of a run's wall-clock start (before noon: the previous evening's night).
pub fn night_clock(start_clock_s: f64) -> f64 {
    if start_clock_s < 12.0 * 3600.0 {
        start_clock_s + vigil_insights::clock::DAY_S
    } else {
        start_clock_s
    }
}

/// What the replay needs besides the two recordings.
pub struct Replay<'a> {
    pub night: &'a str,
    pub model: Option<SleepModel>,
    pub inputs: Vec<InputDigest>,
    pub notes: Vec<String>,
}

/// The resident's id and their room node's source id in a recording.
fn ids(rec: &Recording) -> Result<(String, String, String), String> {
    let resident = rec.residents.first().ok_or("recording has no resident")?.id.clone();
    // The room node's device id ("ceiling-node-N") names the apartment ("apt-N").
    let node = rec
        .devices
        .iter()
        .map(|d| d.id.clone())
        .find(|id| id.starts_with("ceiling-node"))
        .ok_or("recording has no ceiling node device")?;
    let apt_id = node.strip_prefix("ceiling-node-").map_or_else(|| rec.meta.id.clone(), |n| format!("apt-{n}"));
    Ok((resident, apt_id, node))
}

/// Run the room node's insights over the recorded outputs.
pub fn replay(rec: &Recording, perception: &PerceptionRecording, r: Replay) -> Result<(NightReport, Vec<vigil_contract::ResidentStatusCard>), String> {
    let (resident, apt_id, node) = ids(rec)?;
    let clock0 = night_clock(rec.meta.start_clock_s as f64);
    let setup = NodeSetup {
        meta: NightMeta { resident_id: resident, apartment_id: apt_id, night: r.night.into(), window: NightWindow::default() },
        epoch: EpochConfig::default(),
        night: NightConfig::default(),
        model: r.model,
        zones: rec.layout.zones.clone(),
        inputs: r.inputs,
        notes: r.notes,
    };
    let mut ins = NodeInsights::new(setup)?;
    // Merge the ceiling node's two output streams in time order.
    let breathing: Vec<&BreathingSample> = rec.breathing.iter().filter(|b| b.source == node).collect();
    let mut bi = 0;
    let mut cards = Vec::new();
    let mut last_card: Option<(vigil_contract::ResidentActivity, bool)> = None;
    for f in &perception.frames {
        while bi < breathing.len() && breathing[bi].t <= f.t {
            ins.breathing(clock0 + breathing[bi].t as f64, breathing[bi].rate_bpm, BreathingFlag::Ok);
            bi += 1;
        }
        ins.perception(clock0 + f.t as f64, f);
        let card = ins.status();
        let key = (card.activity, card.carer_present);
        if last_card != Some(key) {
            last_card = Some(key);
            cards.push(card);
        }
    }
    for b in &breathing[bi..] {
        ins.breathing(clock0 + b.t as f64, b.rate_bpm, BreathingFlag::Ok);
    }
    Ok((ins.finish(), cards))
}

/// The truth of a recording as state changes (resident, every change).
pub fn truth_states(rec: &Recording, resident: &str) -> Vec<StateChange> {
    let mut out: Vec<StateChange> = Vec::new();
    for f in &rec.frames {
        let s = f
            .people
            .iter()
            .find(|p| p.id == resident)
            .map_or(PersonState::OutOfView, |p| p.truth_state);
        if out.last().is_none_or(|c| c.state != s) {
            out.push(StateChange { t: f.t, state: s });
        }
    }
    out
}

/// True path length while truly walking, and true walking time.
fn truth_walking(rec: &Recording, resident: &str) -> (f32, f32) {
    let mut dist = 0.0;
    let mut time = 0.0;
    let mut prev: Option<(f32, [f32; 2])> = None;
    for f in &rec.frames {
        let p = f.people.iter().find(|p| p.id == resident && p.role == Role::Resident);
        let walking = p.is_some_and(|p| matches!(p.truth_state, PersonState::Walking | PersonState::WalkingWithAid));
        match (walking, p, prev) {
            (true, Some(p), Some((t0, q))) => {
                dist += ((p.position[0] - q[0]).powi(2) + (p.position[1] - q[1]).powi(2)).sqrt();
                time += f.t - t0;
                prev = Some((f.t, p.position));
            }
            (true, Some(p), None) => prev = Some((f.t, p.position)),
            _ => prev = None,
        }
    }
    (dist, time)
}

/// Product against truth for one run.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EpisodeScore {
    /// Epochs inside the run with camera frames.
    pub epochs_scored: u32,
    /// Epochs the product marked not observed (resident outside the camera's view): left out of the agreement, never a wrong place.
    pub not_observed_epochs: u32,
    /// Product place equals the true place.
    pub place_agreement: f32,
    /// Per true place: (epochs, of which the product agreed).
    pub place_confusion: Vec<(EpochPlace, EpochPlace, u32)>,
    pub walked_m: f32,
    pub walked_truth_m: f32,
    pub walking_s: f32,
    pub walking_truth_s: f32,
    pub bathroom_epochs: u32,
    pub bathroom_truth_epochs: u32,
    /// Ceiling-radar breathing: mean |estimate - truth| over its estimates.
    pub breathing_estimates: u32,
    pub breathing_mae_bpm: Option<f32>,
    /// Sleep agreement on epochs in bed (None: no sleep model or no sleep truth).
    pub sleep_scored: bool,
    pub notes: Vec<String>,
}

pub fn score(rec: &Recording, report: &NightReport) -> Result<EpisodeScore, String> {
    let (resident, _, node) = ids(rec)?;
    let clock0 = night_clock(rec.meta.start_clock_s as f64);
    let window = NightWindow::default();
    let truth = truth::epochs(window, clock0, rec.meta.duration_s as f64, &truth_states(rec, &resident), &[], &[], 0.1);
    let mut agree = 0u32;
    let mut n = 0u32;
    let mut unseen = 0u32;
    let mut confusion: Vec<(EpochPlace, EpochPlace, u32)> = Vec::new();
    for (i, e) in report.epochs.iter().enumerate() {
        if truth.covered[i] && e.place == EpochPlace::Unseen {
            unseen += 1;
            continue;
        }
        if !truth.covered[i] || e.frames == 0 {
            continue;
        }
        n += 1;
        let t = truth.place[i];
        agree += (t == e.place) as u32;
        match confusion.iter_mut().find(|c| c.0 == t && c.1 == e.place) {
            Some(c) => c.2 += 1,
            None => confusion.push((t, e.place, 1)),
        }
    }
    let (walked_truth, walking_truth_s) = truth_walking(rec, &resident);
    let est: Vec<&BreathingSample> = rec.breathing.iter().filter(|b| b.source == node).collect();
    let mae = (!est.is_empty()).then(|| est.iter().map(|b| (b.rate_bpm - b.truth_bpm).abs()).sum::<f32>() / est.len() as f32);
    let bathroom = |p: &[EpochPlace]| p.iter().filter(|x| **x == EpochPlace::InBathroom).count() as u32;
    let product_places: Vec<EpochPlace> = report.epochs.iter().map(|e| e.place).collect();
    Ok(EpisodeScore {
        epochs_scored: n,
        not_observed_epochs: unseen,
        place_agreement: if n > 0 { agree as f32 / n as f32 } else { 0.0 },
        place_confusion: confusion,
        walked_m: report.summary.mobility.walking_distance_m,
        walked_truth_m: walked_truth,
        walking_s: report.summary.mobility.walking_s,
        walking_truth_s,
        bathroom_epochs: bathroom(&product_places),
        bathroom_truth_epochs: bathroom(&truth.place),
        breathing_estimates: est.len() as u32,
        breathing_mae_bpm: mae,
        sleep_scored: report.epochs.iter().any(|e| e.asleep.is_some()),
        notes: vec![
            "One recorded run; no sleep truth in an apartment recording (sleep is scored on night logs).".into(),
            format!("{} of {} window epochs inside the run.", truth.covered.iter().filter(|c| **c).count(), window.epochs()),
        ],
    })
}

