//! Cloud: suggested changes to the care plan's fall-risk level, for staff to
//! accept or reject.
//!
//! NICE NG249 1.1.1 advises against falls-risk prediction tools, so this
//! does not score risk. It reports night-time observations that published
//! studies associate with falls, against fixed thresholds taken from those
//! studies, and asks staff to review the matching items of the
//! comprehensive falls assessment (NG249 1.2.2). A suggestion raises the
//! level by one step; lowering is suggested only once every observation
//! behind the last accepted raise has been below its threshold for
//! `resolve_nights` nights.
//!
//! Triggers, each on the mean over the last `recent_nights` nights (with a
//! value on at least `min_nights` of them):
//! - bathroom visits during the main sleep period >= 2 a night (Stewart et
//!   al. 1992: nocturia twice or more a night, OR 1.84; Pesonen et al.
//!   2020: nocturia, pooled RR 1.20);
//! - total sleep <= 5 h a night (Stone et al. 2008: OR 1.52);
//! - sleep efficiency < 70 % (Stone et al. 2008: OR 1.36);
//! - bed exits or wake-ups risen from the resident's baseline
//!   (crate::behaviour change; Stone et al. 2008: sleep fragmentation).

use crate::behaviour::{self, BehaviourConfig};
use crate::evidence::{self, Evidence};
use vigil_contract::{
    DesignValue, FallRisk, InsightMetric, NightSummary, Provenance, ProvenanceKind, RiskSuggestion, SuggestionDecision,
    SuggestionReason, SuggestionStatus,
};

#[derive(Clone, Debug)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct RiskConfig {
    pub recent_nights: usize,
    pub min_nights: usize,
    /// Nights every trigger must stay below threshold before lowering [D: two weeks].
    pub resolve_nights: usize,
    pub nocturia_visits: f32,
    pub short_sleep_s: f32,
    pub low_efficiency: f32,
}

impl Default for RiskConfig {
    fn default() -> Self {
        RiskConfig {
            recent_nights: 7,
            min_nights: 5,
            resolve_nights: 14,
            // Stewart et al. 1992: at least twice a night.
            nocturia_visits: 2.0,
            // Stone et al. 2008: 5 hours or less.
            short_sleep_s: 5.0 * 3600.0,
            // Stone et al. 2008: below 70 % of time in bed.
            low_efficiency: 0.70,
        }
    }
}

impl RiskConfig {
    pub fn parameters(&self) -> Vec<DesignValue> {
        let v = |name: &str, value: f32, unit: &str, kind, note: &str| DesignValue {
            name: name.into(),
            value,
            unit: unit.into(),
            kind,
            note: note.into(),
        };
        let published = ProvenanceKind::Design;
        vec![
            v("recentNights", self.recent_nights as f32, "nights", ProvenanceKind::Design, "nights a trigger is averaged over"),
            v("minNights", self.min_nights as f32, "nights", ProvenanceKind::Design, "nights with a value a trigger needs"),
            v("resolveNights", self.resolve_nights as f32, "nights", ProvenanceKind::Design, "below threshold before lowering"),
            v("nocturiaVisits", self.nocturia_visits, "per night", published, "Stewart et al. 1992 (twice or more a night)"),
            v("shortSleep", self.short_sleep_s, "s", published, "Stone et al. 2008 (5 h or less)"),
            v("lowEfficiency", self.low_efficiency, "", published, "Stone et al. 2008 (below 70 %)"),
        ]
    }
}

fn level(r: FallRisk) -> u8 {
    match r {
        FallRisk::Low => 0,
        FallRisk::Medium => 1,
        FallRisk::High => 2,
    }
}

fn up(r: FallRisk) -> FallRisk {
    match r {
        FallRisk::Low => FallRisk::Medium,
        _ => FallRisk::High,
    }
}

fn down(r: FallRisk) -> FallRisk {
    match r {
        FallRisk::High => FallRisk::Medium,
        _ => FallRisk::Low,
    }
}

fn mean_of(nights: &[NightSummary], m: InsightMetric, min: usize) -> Option<(f32, u32)> {
    let v: Vec<f32> = nights.iter().filter_map(|n| behaviour::value(n, m)).collect();
    (v.len() >= min).then(|| (v.iter().sum::<f32>() / v.len() as f32, v.len() as u32))
}

fn hours(s: f32) -> String {
    format!("{} h {:02} min", (s / 3600.0) as u32, ((s % 3600.0) / 60.0).round() as u32)
}

/// The triggers that hold on `recent` (and the behaviour baseline on `all`).
pub fn triggers(all: &[NightSummary], cfg: &RiskConfig, bcfg: &BehaviourConfig) -> Vec<SuggestionReason> {
    let recent = &all[all.len().saturating_sub(cfg.recent_nights)..];
    let reason = |metric, value: f32, nights, baseline, threshold, text: String, ev: &[Evidence]| SuggestionReason {
        metric,
        value,
        nights,
        baseline,
        threshold,
        text,
        evidence: ev.iter().map(Evidence::to_ref).collect(),
    };
    let baseline = |m| behaviour::change(m, all, bcfg).map(|c| c.baseline_median);
    let mut out = Vec::new();
    if let Some((v, n)) = mean_of(recent, InsightMetric::BathroomVisits, cfg.min_nights) {
        if v >= cfg.nocturia_visits {
            out.push(reason(
                InsightMetric::BathroomVisits,
                v,
                n,
                baseline(InsightMetric::BathroomVisits),
                cfg.nocturia_visits,
                format!("{v:.1} bathroom visits a night during sleep over the last {n} nights. Getting up twice or more a night to pass urine is associated with more falls."),
                &[evidence::STEWART_1992, evidence::PESONEN_2020],
            ));
        }
    }
    if let Some((v, n)) = mean_of(recent, InsightMetric::TotalSleepS, cfg.min_nights) {
        if v <= cfg.short_sleep_s {
            out.push(reason(
                InsightMetric::TotalSleepS,
                v,
                n,
                baseline(InsightMetric::TotalSleepS),
                cfg.short_sleep_s,
                format!("{} of sleep a night on average over the last {n} nights. Sleeping 5 hours or less is associated with more falls.", hours(v)),
                &[evidence::STONE_2008],
            ));
        }
    }
    if let Some((v, n)) = mean_of(recent, InsightMetric::Efficiency, cfg.min_nights) {
        if v < cfg.low_efficiency {
            out.push(reason(
                InsightMetric::Efficiency,
                v,
                n,
                baseline(InsightMetric::Efficiency),
                cfg.low_efficiency,
                format!("Asleep {:.0} % of the time in bed over the last {n} nights. Below 70 % is associated with more falls.", v * 100.0),
                &[evidence::STONE_2008],
            ));
        }
    }
    for m in [InsightMetric::BedExits, InsightMetric::WakeUps] {
        if let Some(c) = behaviour::change(m, all, bcfg).filter(|c| c.rising) {
            let what = if m == InsightMetric::BedExits { "bed exits" } else { "wake-ups" };
            out.push(reason(
                m,
                c.recent_mean,
                c.recent_nights,
                Some(c.baseline_median),
                c.baseline_median + behaviour::min_difference(m),
                format!(
                    "{:.1} {what} a night over the last {} nights, up from {:.1} usually. More broken sleep is associated with more falls.",
                    c.recent_mean, c.recent_nights, c.baseline_median
                ),
                &[evidence::STONE_2008],
            ));
        }
    }
    out
}

fn review_items(reasons: &[SuggestionReason]) -> Vec<String> {
    let mut items: Vec<String> = Vec::new();
    let mut add = |s: &str| {
        if !items.iter().any(|x| x == s) {
            items.push(s.into());
        }
    };
    for r in reasons {
        match r.metric {
            InsightMetric::BathroomVisits => add(evidence::REVIEW_URINARY_CONTINENCE),
            InsightMetric::TotalSleepS | InsightMetric::Efficiency | InsightMetric::WakeUps => {
                add(evidence::REVIEW_MEDICATION);
                add(evidence::REVIEW_COGNITION_MOOD);
            }
            InsightMetric::BedExits => {
                add(evidence::REVIEW_GAIT_MOBILITY);
                add(evidence::REVIEW_URINARY_CONTINENCE);
            }
            _ => {}
        }
    }
    items
}

/// A new suggestion for `resident_id` after the newest night of `nights`
/// (oldest first), given the care plan's current level and the earlier
/// suggestions (oldest first). None when nothing new is to be said.
pub fn suggest(
    resident_id: &str,
    current: FallRisk,
    nights: &[NightSummary],
    history: &[RiskSuggestion],
    cfg: &RiskConfig,
    bcfg: &BehaviourConfig,
    provenance: Provenance,
) -> Option<RiskSuggestion> {
    let last_night = nights.last()?.night.clone();
    let reasons = triggers(nights, cfg, bcfg);
    let pending = history.iter().any(|s| s.status == SuggestionStatus::Pending);
    let mut parameters = cfg.parameters();
    parameters.extend(behaviour::parameters(bcfg));
    let make = |proposed: FallRisk, reasons: Vec<SuggestionReason>| RiskSuggestion {
        id: format!("{resident_id}/{last_night}/{proposed:?}"),
        resident_id: resident_id.into(),
        created_night: last_night.clone(),
        current,
        proposed,
        review_items: review_items(&reasons),
        reasons,
        status: SuggestionStatus::Pending,
        decided_by: None,
        decided_at: None,
        note: None,
        provenance: provenance.clone(),
        parameters: parameters.clone(),
    };
    if pending {
        return None;
    }
    if !reasons.is_empty() {
        if current == FallRisk::High {
            return None;
        }
        // The same observations were already put to staff and rejected:
        // only ask again if they have worsened.
        let rejected = history.iter().rev().find(|s| s.status == SuggestionStatus::Rejected && s.current == current);
        if let Some(r) = rejected {
            let worse = reasons.iter().any(|n| {
                r.reasons.iter().find(|o| o.metric == n.metric).is_none_or(|o| match n.metric {
                    InsightMetric::TotalSleepS | InsightMetric::Efficiency => n.value < o.value,
                    _ => n.value > o.value,
                })
            });
            if !worse {
                return None;
            }
        }
        return Some(make(up(current), reasons));
    }
    // Nothing holds now: lower only after an accepted raise whose
    // observations have all stayed below threshold for resolve_nights.
    let raised = history.iter().rev().find(|s| s.status == SuggestionStatus::Accepted)?;
    if raised.proposed != current || level(raised.proposed) <= level(raised.current) {
        return None;
    }
    let since = nights.iter().position(|n| n.night == raised.created_night)?;
    let after = &nights[since + 1..];
    if after.len() < cfg.resolve_nights {
        return None;
    }
    let clear = (0..cfg.resolve_nights).all(|k| {
        let upto = &nights[..nights.len() - k];
        triggers(upto, cfg, bcfg).is_empty()
    });
    clear.then(|| {
        let mut s = make(down(current), Vec::new());
        s.review_items = vec![format!(
            "The observations behind the change of {} have stayed below their thresholds for {} nights.",
            raised.created_night, cfg.resolve_nights
        )];
        s
    })
}

/// Apply staff's decision. Only a pending suggestion can be decided.
pub fn decide(s: &mut RiskSuggestion, d: &SuggestionDecision) -> Result<(), String> {
    if d.suggestion_id != s.id {
        return Err(format!("decision for {} applied to {}", d.suggestion_id, s.id));
    }
    if s.status != SuggestionStatus::Pending {
        return Err(format!("{} is already {:?}", s.id, s.status));
    }
    s.status = if d.accept { SuggestionStatus::Accepted } else { SuggestionStatus::Rejected };
    s.decided_by = Some(d.by.clone());
    s.decided_at = Some(d.at.clone());
    s.note = d.note.clone();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::behaviour::tests::night;

    fn prov() -> Provenance {
        Provenance { kind: ProvenanceKind::MeasuredInSim, method: "t".into(), inputs: vec![], notes: vec![] }
    }

    fn run(nights: &[NightSummary], current: FallRisk, history: &[RiskSuggestion]) -> Option<RiskSuggestion> {
        suggest("r", current, nights, history, &RiskConfig::default(), &BehaviourConfig::default(), prov())
    }

    #[test]
    fn nocturia_raises_one_step_with_its_evidence_and_review_item() {
        let nights: Vec<_> = (0..10).map(|i| night(i, if i >= 3 { 3 } else { 0 }, 7.0)).collect();
        let s = run(&nights, FallRisk::Low, &[]).unwrap();
        assert_eq!(s.proposed, FallRisk::Medium);
        assert!(s.reasons.iter().any(|r| r.metric == InsightMetric::BathroomVisits));
        assert!(s.reasons[0].evidence.iter().any(|e| e.id == "stewart1992"));
        assert!(s.review_items.iter().any(|i| i.starts_with("Urinary continence")));
    }

    #[test]
    fn quiet_nights_suggest_nothing_and_a_pending_one_blocks_another() {
        let quiet: Vec<_> = (0..10).map(|i| night(i, 0, 7.0)).collect();
        assert!(run(&quiet, FallRisk::Low, &[]).is_none());
        let busy: Vec<_> = (0..10).map(|i| night(i, 3, 7.0)).collect();
        let s = run(&busy, FallRisk::Low, &[]).unwrap();
        assert!(run(&busy, FallRisk::Low, &[s]).is_none());
    }

    #[test]
    fn a_rejected_suggestion_returns_only_when_worse() {
        let busy: Vec<_> = (0..10).map(|i| night(i, 2, 7.0)).collect();
        let mut s = run(&busy, FallRisk::Low, &[]).unwrap();
        let d = SuggestionDecision { suggestion_id: s.id.clone(), accept: false, by: "nurse".into(), at: "t".into(), note: None };
        decide(&mut s, &d).unwrap();
        assert!(decide(&mut s, &d).is_err(), "decided twice");
        assert!(run(&busy, FallRisk::Low, &[s.clone()]).is_none());
        let worse: Vec<_> = (0..10).map(|i| night(i, 4, 7.0)).collect();
        assert!(run(&worse, FallRisk::Low, &[s]).is_some());
    }

    #[test]
    fn lowering_after_two_clear_weeks_following_an_accepted_raise() {
        let mut nights: Vec<_> = (0..10).map(|i| night(i, 3, 7.0)).collect();
        let mut s = run(&nights, FallRisk::Low, &[]).unwrap();
        let d = SuggestionDecision { suggestion_id: s.id.clone(), accept: true, by: "nurse".into(), at: "t".into(), note: None };
        decide(&mut s, &d).unwrap();
        for i in 10..30 {
            nights.push(night(i, 0, 7.0));
        }
        let low = run(&nights, FallRisk::Medium, &[s]).unwrap();
        assert_eq!(low.proposed, FallRisk::Low);
    }
}
