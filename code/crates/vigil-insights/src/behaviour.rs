//! Cloud: common behaviours over a resident's nights and changes from
//! their own baseline.
//!
//! The baseline is every night before the recent window; a metric has
//! changed when the recent mean lies at least `min_z` robust spreads
//! (1.4826 x MAD, the normal-consistent median absolute deviation) from the
//! baseline median and differs by at least the metric's smallest meaningful
//! difference [D]. Nights without a value (no main sleep period) are left
//! out of that metric.

use vigil_contract::{
    BehaviourChange, BehaviourSummary, DesignValue, InsightMetric, MetricStat, NightSummary, Provenance, ProvenanceKind,
};

#[derive(Clone, Debug)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct BehaviourConfig {
    /// Most recent nights compared with the baseline [D: one week].
    pub recent_nights: usize,
    /// Fewest baseline nights for a change to be reported [D: one week].
    pub min_baseline_nights: usize,
    /// Robust z beyond which a metric has changed [D].
    pub min_z: f32,
}

impl Default for BehaviourConfig {
    fn default() -> Self {
        BehaviourConfig {
            recent_nights: 7,
            min_baseline_nights: 7,
            min_z: 2.0,
        }
    }
}

pub const METRICS: [InsightMetric; 12] = [
    InsightMetric::BedtimeS,
    InsightMetric::SleepOnsetLatencyS,
    InsightMetric::FinalWakeS,
    InsightMetric::TotalSleepS,
    InsightMetric::Efficiency,
    InsightMetric::WasoS,
    InsightMetric::WakeUps,
    InsightMetric::BedExits,
    InsightMetric::BathroomVisits,
    InsightMetric::OutOfRoomS,
    InsightMetric::BreathingMedianBpm,
    InsightMetric::MovementPerHour,
];

/// A metric's value on a night, if it has one.
pub fn value(n: &NightSummary, m: InsightMetric) -> Option<f32> {
    let has_period = n.bedtime_s.is_some();
    match m {
        InsightMetric::BedtimeS => n.bedtime_s,
        InsightMetric::SleepOnsetLatencyS => n.sleep_onset_latency_s,
        InsightMetric::FinalWakeS => n.final_wake_s,
        InsightMetric::TotalSleepS => has_period.then_some(n.total_sleep_s),
        InsightMetric::Efficiency => n.efficiency,
        InsightMetric::WasoS => n.sleep_onset_s.map(|_| n.waso_s),
        InsightMetric::WakeUps => n.sleep_onset_s.map(|_| n.wake_ups as f32),
        InsightMetric::BedExits => has_period.then_some(n.bed_exits as f32),
        InsightMetric::BathroomVisits => has_period.then_some(n.bathroom_visits as f32),
        InsightMetric::OutOfRoomS => has_period.then_some(n.out_of_room_s),
        InsightMetric::BreathingMedianBpm => n.breathing_median_bpm,
        InsightMetric::MovementPerHour => n.movement_per_hour,
    }
}

/// Smallest difference worth reporting, in the metric's unit [D].
pub fn min_difference(m: InsightMetric) -> f32 {
    match m {
        InsightMetric::BedtimeS | InsightMetric::FinalWakeS => 30.0 * 60.0,
        InsightMetric::SleepOnsetLatencyS => 15.0 * 60.0,
        InsightMetric::TotalSleepS => 45.0 * 60.0,
        InsightMetric::Efficiency => 0.05,
        InsightMetric::WasoS => 20.0 * 60.0,
        InsightMetric::WakeUps | InsightMetric::BedExits | InsightMetric::BathroomVisits => 1.0,
        InsightMetric::OutOfRoomS => 15.0 * 60.0,
        InsightMetric::BreathingMedianBpm => 2.0,
        InsightMetric::MovementPerHour => 4.0,
    }
}

fn median(v: &[f32]) -> f32 {
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    let n = s.len();
    if n % 2 == 1 {
        s[n / 2]
    } else {
        0.5 * (s[n / 2 - 1] + s[n / 2])
    }
}

pub fn stat(m: InsightMetric, v: &[f32]) -> Option<MetricStat> {
    if v.is_empty() {
        return None;
    }
    let n = v.len() as f32;
    let mean = v.iter().sum::<f32>() / n;
    let sd = if v.len() > 1 { (v.iter().map(|x| (x - mean).powi(2)).sum::<f32>() / (n - 1.0)).sqrt() } else { 0.0 };
    Some(MetricStat {
        metric: m,
        nights: v.len() as u32,
        mean,
        sd,
        median: median(v),
        min: v.iter().copied().fold(f32::INFINITY, f32::min),
        max: v.iter().copied().fold(f32::NEG_INFINITY, f32::max),
    })
}

/// Robust spread of a baseline: 1.4826 x MAD, floored at a quarter of the
/// metric's smallest meaningful difference so a very regular resident does
/// not turn noise into a change [D].
fn spread(m: InsightMetric, v: &[f32]) -> f32 {
    let med = median(v);
    let dev: Vec<f32> = v.iter().map(|x| (x - med).abs()).collect();
    (1.4826 * median(&dev)).max(0.25 * min_difference(m))
}

/// The change of one metric, if any. `nights` is oldest first.
pub fn change(m: InsightMetric, nights: &[NightSummary], cfg: &BehaviourConfig) -> Option<BehaviourChange> {
    if nights.len() < cfg.recent_nights + cfg.min_baseline_nights {
        return None;
    }
    let (base, recent) = nights.split_at(nights.len() - cfg.recent_nights);
    let b: Vec<f32> = base.iter().filter_map(|n| value(n, m)).collect();
    let r: Vec<f32> = recent.iter().filter_map(|n| value(n, m)).collect();
    if b.len() < cfg.min_baseline_nights || r.len() * 2 < cfg.recent_nights {
        return None;
    }
    let med = median(&b);
    let s = spread(m, &b);
    let mean = r.iter().sum::<f32>() / r.len() as f32;
    let z = (mean - med) / s;
    (z.abs() >= cfg.min_z && (mean - med).abs() >= min_difference(m)).then_some(BehaviourChange {
        metric: m,
        recent_nights: r.len() as u32,
        recent_mean: mean,
        baseline_nights: b.len() as u32,
        baseline_median: med,
        baseline_spread: s,
        z,
        rising: mean > med,
    })
}

pub fn parameters(cfg: &BehaviourConfig) -> Vec<DesignValue> {
    let d = |name: &str, value: f32, unit: &str, note: &str| DesignValue {
        name: name.into(),
        value,
        unit: unit.into(),
        kind: ProvenanceKind::Design,
        note: note.into(),
    };
    let mut p = vec![
        d("recentNights", cfg.recent_nights as f32, "nights", "recent window compared with the baseline"),
        d("minBaselineNights", cfg.min_baseline_nights as f32, "nights", "fewest baseline nights for a change"),
        d("minZ", cfg.min_z, "", "robust z (1.4826 x MAD) beyond which a metric changed"),
    ];
    for m in METRICS {
        p.push(d(&format!("minDifference.{m:?}"), min_difference(m), "metric unit", "smallest meaningful difference"));
    }
    p
}

/// Common behaviours and changes over `nights` (oldest first, one resident).
pub fn summarise(resident_id: &str, nights: &[NightSummary], cfg: &BehaviourConfig, provenance: Provenance) -> BehaviourSummary {
    let stats = METRICS
        .iter()
        .filter_map(|&m| stat(m, &nights.iter().filter_map(|n| value(n, m)).collect::<Vec<_>>()))
        .collect();
    let changes = METRICS.iter().filter_map(|&m| change(m, nights, cfg)).collect();
    BehaviourSummary {
        resident_id: resident_id.into(),
        nights: nights.len() as u32,
        first_night: nights.first().map(|n| n.night.clone()).unwrap_or_default(),
        last_night: nights.last().map(|n| n.night.clone()).unwrap_or_default(),
        stats,
        changes,
        provenance,
        parameters: parameters(cfg),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use vigil_contract::MobilitySummary;

    pub fn night(i: usize, bathroom: u32, total_sleep_h: f32) -> NightSummary {
        NightSummary {
            resident_id: "r".into(),
            apartment_id: "a".into(),
            night: format!("n{i:02}"),
            window_start_s: 0.0,
            window_end_s: 1.0,
            coverage: 1.0,
            bedtime_s: Some(79_200.0),
            sleep_onset_s: Some(80_400.0),
            final_wake_s: Some(110_000.0),
            rise_s: Some(111_000.0),
            sleep_onset_latency_s: Some(1200.0),
            sleep_period_s: 31_800.0,
            time_in_bed_s: 30_000.0,
            total_sleep_s: total_sleep_h * 3600.0,
            waso_s: 1800.0,
            efficiency: Some(total_sleep_h * 3600.0 / 31_800.0),
            wake_ups: 2,
            bed_exits: bathroom,
            bathroom_visits: bathroom,
            bathroom_s: bathroom as f32 * 300.0,
            out_of_room_visits: 0,
            out_of_room_s: 0.0,
            breathing_samples: 10,
            breathing_median_bpm: Some(14.0),
            breathing_p10_bpm: Some(13.0),
            breathing_p90_bpm: Some(15.0),
            movement_per_hour: Some(3.0),
            not_observed_s: 0.0,
            mobility: MobilitySummary {
                walking_s: 0.0,
                walking_distance_m: 0.0,
                mean_walking_speed_m_s: 0.0,
                sit_to_stand_count: 0,
                uses_aid_fraction: 0.0,
            },
            provenance: Provenance { kind: ProvenanceKind::MeasuredInSim, method: "t".into(), inputs: vec![], notes: vec![] },
            parameters: vec![],
        }
    }

    #[test]
    fn rising_bathroom_visits_are_a_change_steady_ones_are_not() {
        let cfg = BehaviourConfig::default();
        let mut nights: Vec<_> = (0..14).map(|i| night(i, (i % 2) as u32, 7.0)).collect();
        assert!(change(InsightMetric::BathroomVisits, &nights, &cfg).is_none());
        for (k, n) in nights.iter_mut().enumerate().skip(7) {
            *n = night(k, 3, 7.0);
        }
        let c = change(InsightMetric::BathroomVisits, &nights, &cfg).unwrap();
        assert!(c.rising && c.recent_mean == 3.0 && c.baseline_median == 0.0);
        assert!(change(InsightMetric::TotalSleepS, &nights, &cfg).is_none());
    }

    #[test]
    fn too_few_nights_report_no_change() {
        let nights: Vec<_> = (0..10).map(|i| night(i, if i > 5 { 4 } else { 0 }, 7.0)).collect();
        assert!(change(InsightMetric::BathroomVisits, &nights, &BehaviourConfig::default()).is_none());
    }
}
