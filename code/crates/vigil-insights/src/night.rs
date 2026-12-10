//! Room node, step 3: one night's summary and timeline from the scored
//! epochs. Only these leave the device.
//!
//! Definitions [D], applied the same way to the product's epochs and, for
//! scoring, to the simulator's truth (vigil-insights-lab):
//! - Main sleep period: in-bed bouts joined across out-of-bed gaps up to
//!   `merge_gap_s` (night toilet trips do not end the night); the joined
//!   span with the most sleep, if it holds at least `min_sleep_s` of sleep.
//!   Bedtime is its first in-bed epoch, the rise the end of its last.
//! - Sleep onset: the first epoch of the first run of `onset_epochs` sleep
//!   epochs in the period; the final wake: the end of its last sleep epoch.
//! - Wake-up: a run of at least `wake_bout_epochs` awake epochs (in or out
//!   of bed) between onset and the final wake.
//! - Bed exit: in bed or on the edge, then out of bed (in the room, on the
//!   floor, bathroom, out of the apartment) inside the period; the rise is
//!   not one.
//! - Bathroom visit / out-of-room visit: a run of such epochs inside the
//!   period (a bathroom visit is the product's proxy for a night void).
//! - Efficiency: total sleep / (rise - bedtime), the time-in-bed basis of
//!   the actigraphy studies the suggestions cite (Stone et al. 2008).

use crate::clock::{NightWindow, EPOCH_S};
use vigil_contract::{
    ActivityEpoch, DesignValue, EpochPlace, MobilitySummary, NightSummary, Provenance, ProvenanceKind, ResidentActivity,
    SleepTimeline, TimelineSegment,
};

#[derive(Clone, Debug)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct NightConfig {
    /// Out-of-bed gaps up to this long stay inside one sleep period, s [D].
    pub merge_gap_s: f64,
    /// A period needs at least this much sleep, s [D].
    pub min_sleep_s: f64,
    /// Sleep onset needs this many consecutive sleep epochs [D: 10 min].
    pub onset_epochs: usize,
    /// A wake-up lasts at least this many epochs [D: 2 min].
    pub wake_bout_epochs: usize,
}

impl Default for NightConfig {
    fn default() -> Self {
        NightConfig {
            merge_gap_s: 3600.0,
            min_sleep_s: 3600.0,
            onset_epochs: 20,
            wake_bout_epochs: 4,
        }
    }
}

impl NightConfig {
    pub fn parameters(&self) -> Vec<DesignValue> {
        let d = |name: &str, value: f64, unit: &str, note: &str| DesignValue {
            name: name.into(),
            value: value as f32,
            unit: unit.into(),
            kind: ProvenanceKind::Design,
            note: note.into(),
        };
        vec![
            d("epoch", EPOCH_S, "s", "scoring epoch of polysomnography and de Chazal et al. 2011"),
            d("mergeGap", self.merge_gap_s, "s", "out-of-bed gaps kept inside one sleep period"),
            d("minSleep", self.min_sleep_s, "s", "least sleep for a main sleep period"),
            d("onsetRun", self.onset_epochs as f64 * EPOCH_S, "s", "consecutive sleep that marks sleep onset"),
            d("wakeBout", self.wake_bout_epochs as f64 * EPOCH_S, "s", "shortest wake bout counted as a wake-up"),
        ]
    }
}

/// Who and which night a summary is for.
#[derive(Clone, Debug)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct NightMeta {
    pub resident_id: String,
    pub apartment_id: String,
    pub night: String,
    pub window: NightWindow,
}

/// The main sleep period: epoch range [first, last] (inclusive, in bed at both ends).
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct Period {
    pub first: usize,
    pub last: usize,
}

fn in_bed(p: EpochPlace) -> bool {
    p == EpochPlace::InBed
}

fn bedside(p: EpochPlace) -> bool {
    matches!(p, EpochPlace::InBed | EpochPlace::OnBedEdge)
}

/// The main sleep period, if any (see the module docs).
pub fn main_period(place: &[EpochPlace], asleep: &[bool], cfg: &NightConfig) -> Option<Period> {
    let merge = (cfg.merge_gap_s / EPOCH_S).round() as usize;
    let mut spans: Vec<Period> = Vec::new();
    let mut i = 0;
    while i < place.len() {
        if !in_bed(place[i]) {
            i += 1;
            continue;
        }
        let first = i;
        let mut last = i;
        let mut j = i + 1;
        while j < place.len() {
            if in_bed(place[j]) {
                last = j;
                j += 1;
            } else if j - last > merge {
                break;
            } else {
                j += 1;
            }
        }
        spans.push(Period { first, last });
        i = last + 1;
    }
    let sleep = |p: &Period| asleep[p.first..=p.last].iter().filter(|a| **a).count();
    let min = (cfg.min_sleep_s / EPOCH_S).ceil() as usize;
    spans.into_iter().filter(|p| sleep(p) >= min).max_by_key(sleep)
}

/// Runs of `pred` within [a, b]: (start, len).
fn runs(len: usize, a: usize, b: usize, pred: impl Fn(usize) -> bool) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = a;
    while i <= b && i < len {
        if pred(i) {
            let s = i;
            while i <= b && i < len && pred(i) {
                i += 1;
            }
            out.push((s, i - s));
        } else {
            i += 1;
        }
    }
    out
}

/// Sleep-period figures of one night, from places and sleep flags (shared
/// by the product's summary and the truth's in the lab).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct SleepFigures {
    pub period: Option<Period>,
    pub onset: Option<usize>,
    /// Last sleep epoch.
    pub final_sleep: Option<usize>,
    pub total_sleep_epochs: usize,
    pub in_bed_epochs: usize,
    pub wake_ups: u32,
    pub bed_exits: u32,
    pub bathroom_visits: u32,
    pub bathroom_epochs: usize,
    pub out_of_room_visits: u32,
    pub out_of_room_epochs: usize,
}

pub fn sleep_figures(place: &[EpochPlace], asleep: &[bool], cfg: &NightConfig) -> SleepFigures {
    let n = place.len();
    let Some(period) = main_period(place, asleep, cfg) else {
        return SleepFigures::default();
    };
    let (a, b) = (period.first, period.last);
    let onset = runs(n, a, b, |i| asleep[i]).into_iter().find(|(_, l)| *l >= cfg.onset_epochs).map(|(s, _)| s);
    let final_sleep = (a..=b).rev().find(|&i| asleep[i]);
    let mut f = SleepFigures {
        period: Some(period),
        onset,
        final_sleep,
        in_bed_epochs: (a..=b).filter(|&i| in_bed(place[i])).count(),
        ..SleepFigures::default()
    };
    if let (Some(o), Some(w)) = (onset, final_sleep) {
        f.total_sleep_epochs = (o..=w).filter(|&i| asleep[i]).count();
        f.wake_ups = runs(n, o, w, |i| !asleep[i]).iter().filter(|(_, l)| *l >= cfg.wake_bout_epochs).count() as u32;
    }
    for i in a + 1..=b {
        let out = !bedside(place[i]) && !matches!(place[i], EpochPlace::NoData | EpochPlace::Unseen);
        if out && bedside(place[i - 1]) {
            f.bed_exits += 1;
        }
    }
    let visits = |p: EpochPlace| runs(n, a, b, |i| place[i] == p);
    let bath = visits(EpochPlace::InBathroom);
    f.bathroom_visits = bath.len() as u32;
    f.bathroom_epochs = bath.iter().map(|r| r.1).sum();
    let out = visits(EpochPlace::OutOfRoom);
    f.out_of_room_visits = out.len() as u32;
    f.out_of_room_epochs = out.iter().map(|r| r.1).sum();
    f
}

fn percentile(sorted: &[f32], p: f64) -> Option<f32> {
    if sorted.is_empty() {
        return None;
    }
    let x = p * (sorted.len() - 1) as f64;
    let (i, frac) = (x.floor() as usize, x - x.floor());
    let hi = sorted[(i + 1).min(sorted.len() - 1)];
    Some(sorted[i] + (hi - sorted[i]) * frac as f32)
}

/// Mobility over a set of epochs (the night window, or a day on the Day page).
pub fn mobility(epochs: &[ActivityEpoch]) -> MobilitySummary {
    let walking_s: f32 = epochs.iter().map(|e| e.walking_s).sum();
    let aid_s: f32 = epochs.iter().map(|e| e.aid_walking_s).sum();
    let walked: f32 = epochs.iter().map(|e| e.walked_m).sum();
    MobilitySummary {
        walking_s,
        walking_distance_m: walked,
        mean_walking_speed_m_s: if walking_s > 0.0 { walked / walking_s } else { 0.0 },
        sit_to_stand_count: epochs.iter().map(|e| e.sit_to_stand as u32).sum(),
        uses_aid_fraction: if walking_s > 0.0 { aid_s / walking_s } else { 0.0 },
    }
}

/// What the timeline shows for an epoch.
pub fn activity(e: &ActivityEpoch) -> ResidentActivity {
    match e.place {
        EpochPlace::InBed => match e.asleep {
            Some(true) => ResidentActivity::Asleep,
            Some(false) => ResidentActivity::AwakeInBed,
            None => ResidentActivity::InBed,
        },
        EpochPlace::OnBedEdge => ResidentActivity::OnBedEdge,
        EpochPlace::UpInRoom => ResidentActivity::UpInRoom,
        EpochPlace::OnFloor => ResidentActivity::OnFloor,
        EpochPlace::InBathroom => ResidentActivity::InBathroom,
        EpochPlace::OutOfRoom => ResidentActivity::OutOfRoom,
        EpochPlace::Unseen => ResidentActivity::NotObserved,
        EpochPlace::NoData => ResidentActivity::NoData,
    }
}

/// Epochs in which the camera ran but the resident was outside its view.
pub fn not_observed_epochs(epochs: &[ActivityEpoch]) -> usize {
    epochs.iter().filter(|e| e.place == EpochPlace::Unseen).count()
}

/// The provenance note that says how much of the window was not observed.
fn note_not_observed(epochs: &[ActivityEpoch], provenance: &mut Provenance) {
    let n = not_observed_epochs(epochs);
    if n > 0 {
        provenance.notes.push(format!(
            "{n} epochs ({:.1} h) not observed: the resident was outside the room node's camera view, neither in the \
             bathroom nor through a door out of the apartment (no living-room node yet); shown as not observed, never as a place.",
            n as f64 * EPOCH_S / 3600.0
        ));
    }
}

/// The timeline: runs of one activity, gap-free over the window.
pub fn timeline(meta: &NightMeta, epochs: &[ActivityEpoch], mut provenance: Provenance) -> SleepTimeline {
    note_not_observed(epochs, &mut provenance);
    let mut segments: Vec<TimelineSegment> = Vec::new();
    for e in epochs {
        let a = activity(e);
        let end = e.start_s + EPOCH_S as f32;
        match segments.last_mut() {
            Some(s) if s.activity == a => s.end_s = end,
            _ => segments.push(TimelineSegment { start_s: e.start_s, end_s: end, activity: a }),
        }
    }
    SleepTimeline {
        resident_id: meta.resident_id.clone(),
        night: meta.night.clone(),
        window_start_s: meta.window.start_s as f32,
        window_end_s: meta.window.end_s as f32,
        segments,
        provenance,
    }
}

/// The night's summary from the room node's scored epochs.
pub fn summarise(
    meta: &NightMeta,
    epochs: &[ActivityEpoch],
    cfg: &NightConfig,
    mut provenance: Provenance,
    mut parameters: Vec<DesignValue>,
) -> NightSummary {
    note_not_observed(epochs, &mut provenance);
    let place: Vec<EpochPlace> = epochs.iter().map(|e| e.place).collect();
    // Without a fitted sleep model there is no sleep period to report.
    let scored = !epochs.is_empty() && epochs.iter().all(|e| e.asleep.is_some());
    let asleep: Vec<bool> = epochs.iter().map(|e| e.asleep == Some(true)).collect();
    let f = if scored { sleep_figures(&place, &asleep, cfg) } else { SleepFigures::default() };
    let start = |i: usize| epochs[i].start_s;
    let end = |i: usize| epochs[i].start_s + EPOCH_S as f32;
    let bedtime = f.period.map(|p| start(p.first));
    let rise = f.period.map(|p| end(p.last));
    let onset = f.onset.map(start);
    let final_wake = f.final_sleep.filter(|_| f.onset.is_some()).map(end);
    let period_s = match (bedtime, rise) {
        (Some(a), Some(b)) => b - a,
        _ => 0.0,
    };
    let total_sleep_s = f.total_sleep_epochs as f32 * EPOCH_S as f32;
    let waso_s = match (onset, final_wake) {
        (Some(o), Some(w)) => (w - o) - total_sleep_s,
        _ => 0.0,
    };
    let mut bpm: Vec<f32> = epochs.iter().filter(|e| e.asleep == Some(true)).filter_map(|e| e.breathing_bpm).collect();
    bpm.sort_by(|a, b| a.total_cmp(b));
    let asleep_h = total_sleep_s / 3600.0;
    let moving = epochs.iter().filter(|e| e.asleep == Some(true) && e.movement > 0).count() as f32;
    let covered = epochs.iter().filter(|e| e.frames > 0).count() as f32;
    parameters.extend(cfg.parameters());
    NightSummary {
        resident_id: meta.resident_id.clone(),
        apartment_id: meta.apartment_id.clone(),
        night: meta.night.clone(),
        window_start_s: meta.window.start_s as f32,
        window_end_s: meta.window.end_s as f32,
        coverage: if epochs.is_empty() { 0.0 } else { covered / epochs.len() as f32 },
        bedtime_s: bedtime,
        sleep_onset_s: onset,
        final_wake_s: final_wake,
        rise_s: rise,
        sleep_onset_latency_s: match (bedtime, onset) {
            (Some(b), Some(o)) => Some(o - b),
            _ => None,
        },
        sleep_period_s: period_s,
        time_in_bed_s: f.in_bed_epochs as f32 * EPOCH_S as f32,
        total_sleep_s,
        waso_s,
        efficiency: (period_s > 0.0).then(|| total_sleep_s / period_s),
        wake_ups: f.wake_ups,
        bed_exits: f.bed_exits,
        bathroom_visits: f.bathroom_visits,
        bathroom_s: f.bathroom_epochs as f32 * EPOCH_S as f32,
        out_of_room_visits: f.out_of_room_visits,
        out_of_room_s: f.out_of_room_epochs as f32 * EPOCH_S as f32,
        breathing_samples: bpm.len() as u32,
        breathing_median_bpm: percentile(&bpm, 0.5),
        breathing_p10_bpm: percentile(&bpm, 0.1),
        breathing_p90_bpm: percentile(&bpm, 0.9),
        movement_per_hour: (asleep_h > 0.0).then(|| moving / asleep_h),
        not_observed_s: not_observed_epochs(epochs) as f32 * EPOCH_S as f32,
        mobility: mobility(epochs),
        provenance,
        parameters,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A scripted night of places and sleep flags, one char per epoch:
    /// 'S' asleep in bed, 'A' awake in bed, 'E' edge, 'U' up, 'B' bathroom,
    /// 'O' out of room, '.' no data.
    fn night(s: &str) -> (Vec<EpochPlace>, Vec<bool>) {
        s.chars()
            .map(|c| match c {
                'S' => (EpochPlace::InBed, true),
                'A' => (EpochPlace::InBed, false),
                'E' => (EpochPlace::OnBedEdge, false),
                'U' => (EpochPlace::UpInRoom, false),
                'B' => (EpochPlace::InBathroom, false),
                'O' => (EpochPlace::OutOfRoom, false),
                _ => (EpochPlace::NoData, false),
            })
            .unzip()
    }

    fn cfg() -> NightConfig {
        NightConfig { merge_gap_s: 10.0 * 30.0, min_sleep_s: 20.0 * 30.0, onset_epochs: 4, wake_bout_epochs: 2 }
    }

    #[test]
    fn figures_of_a_scripted_night() {
        // Evening up, bed, 3 epochs awake, sleep, one 3-epoch wake, a
        // bathroom trip (edge, up, 3 in bathroom, up), back to sleep, rise.
        let s = format!(
            "{}{}{}{}{}{}{}{}",
            "UUUU",
            "AAA",
            "S".repeat(12),
            "AAA",
            "S".repeat(6),
            "EUBBBU",
            "A".to_string() + &"S".repeat(10),
            "AUUU"
        );
        let (p, a) = night(&s);
        let f = sleep_figures(&p, &a, &cfg());
        let per = f.period.unwrap();
        assert_eq!(per.first, 4);
        assert_eq!(p[per.last], EpochPlace::InBed);
        assert_eq!(f.onset, Some(7));
        assert_eq!(f.total_sleep_epochs, 12 + 6 + 10);
        // The 3-epoch wake and the trip (edge..back in bed awake) are wake-ups.
        assert_eq!(f.wake_ups, 2);
        assert_eq!(f.bed_exits, 1);
        assert_eq!(f.bathroom_visits, 1);
        assert_eq!(f.bathroom_epochs, 3);
    }

    #[test]
    fn no_period_without_enough_sleep() {
        let (p, a) = night(&("UUU".to_string() + &"A".repeat(30) + "UUU"));
        assert_eq!(sleep_figures(&p, &a, &cfg()), SleepFigures::default());
    }

    #[test]
    fn a_long_absence_splits_the_night_and_the_longer_sleep_wins() {
        let s = "S".repeat(25) + &"O".repeat(20) + &"S".repeat(40);
        let (p, a) = night(&s);
        let per = main_period(&p, &a, &cfg()).unwrap();
        assert_eq!(per.first, 45);
    }

    #[test]
    fn out_of_view_evenings_are_not_observed_and_counted() {
        use vigil_contract::ProvenanceKind;
        let epoch = |i: usize, place: EpochPlace| ActivityEpoch {
            start_s: (i * 30) as f32,
            place,
            frames: 150,
            movement: 0,
            carer: false,
            breathing_bpm: None,
            asleep: Some(false),
            walked_m: 0.0,
            walking_s: 0.0,
            aid_walking_s: 0.0,
            sit_to_stand: 0,
            radar_motion: 0,
        };
        // An hour on the living-room sofa (out of the bedroom camera's view), then up in the bedroom.
        let epochs: Vec<_> = (0..130).map(|i| epoch(i, if i < 120 { EpochPlace::Unseen } else { EpochPlace::UpInRoom })).collect();
        let w = NightWindow { start_s: 0.0, end_s: 130.0 * 30.0 };
        let meta = NightMeta { resident_id: "r".into(), apartment_id: "a".into(), night: "n".into(), window: w };
        let prov = Provenance { kind: ProvenanceKind::MeasuredInSim, method: "t".into(), inputs: vec![], notes: vec![] };
        let t = timeline(&meta, &epochs, prov.clone());
        assert_eq!(t.segments[0].activity, ResidentActivity::NotObserved);
        assert_eq!(t.segments[1].activity, ResidentActivity::UpInRoom);
        let s = summarise(&meta, &epochs, &NightConfig::default(), prov, Vec::new());
        assert_eq!(s.not_observed_s, 3600.0);
        assert!(s.provenance.notes.iter().any(|n| n.starts_with("120 epochs (1.0 h) not observed")));
        assert_eq!(s.bed_exits, 0);
    }
}
