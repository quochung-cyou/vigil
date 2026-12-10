//! The night's acceptance check: each apartment's events happen as its plan
//! says, from the right part of the system, in order; quiet apartments stay
//! quiet; everyone is back in bed at the end; and the room nodes' breathing
//! estimates track the truth. How many true events the room nodes detected
//! is a score (`misses`, `ApartmentSummary.detection`), reported, not gated.
//! Nobody and nothing jumps: the motion rule's faults (`motion`) fail it.

use crate::errands::{self, Errand};
use crate::motion::MotionFault;
use crate::plan::{NightKind, NightPlan};
use vigil_contract::{
    commissioning_refusal, Acceptance, AcceptanceFinding, AlarmEpisode, ApartmentNightLog, CareEvent, EpisodeUpdate, HomeNightLog,
    UncalibratedAidPlace, WingRecording, STAFF_APP,
};
use vigil_core::care::{EventKind, Severity};
use vigil_core::state::PersonState;
use vigil_radar::acceptance::{self, LimitTest, BREATHING_ALPHA, OUTSIDE_LOA_SHARE, POWER_AT_LOA_MULTIPLE, WEAK_POWER};

/// A room node's breathing estimate is judged against this limit, bpm: the
/// product's measured 95 % limits of agreement (vigil-radar VALIDATED_LOA_BPM),
/// the day check's limit for its ceiling source.
pub const BREATHING_TOL_BPM: f32 = vigil_world::radar_link::VALIDATED_LOA_BPM;

/// Each apartment's room-node breathing estimates, (rate, truth), from its
/// night log, in the recording's apartment order (none without a night log).
fn node_estimates(rec: &WingRecording, logs: &HomeNightLog) -> Vec<Vec<(f32, f32)>> {
    rec.apartments
        .iter()
        .map(|apt| {
            logs.apartments
                .iter()
                .find(|l| l.apartment_id == apt.id)
                .into_iter()
                .flat_map(|l| l.breathing.iter())
                .filter(|b| b.source == apt.ceiling_node_id)
                .map(|b| (b.rate_bpm, b.truth_bpm))
                .collect()
        })
        .collect()
}

/// The night's family for the breathing test: the apartments whose room
/// node has estimates, as the day check's is its radar sources with
/// estimates (vigil-day check.rs breathing_verdicts). The threshold is
/// acceptance::threshold of it, BREATHING_ALPHA split over them: 0.05 / 8 =
/// 0.00625 for the wing's eight.
pub fn breathing_family(estimates: &[Vec<(f32, f32)>]) -> usize {
    estimates.iter().filter(|e| !e.is_empty()).count()
}

/// A room node's breathing estimates, (rate, truth), by the day check's
/// pre-registered test (vigil-day check.rs breathing_verdicts; its one
/// implementation, vigil-radar acceptance): k of the n estimates more than
/// BREATHING_TOL_BPM from the truth (acceptance::outside_limit, in f32), and
/// the node fails when P(Binomial(n, OUTSIDE_LOA_SHARE) >= k) is below
/// BREATHING_ALPHA split over the night's `family` (breathing_family). No
/// estimates at all fail as `breathing-none`. None: it passes.
fn breathing_failure(id: &str, tag: &str, node: &str, estimates: &[(f32, f32)], family: usize) -> Option<Failure> {
    let test = acceptance::limit_test(estimates.iter().copied(), BREATHING_TOL_BPM);
    if test.n == 0 {
        return Some(Failure::new(id, "breathing-none", format!("{tag}: no breathing estimates from {node}")));
    }
    let threshold = acceptance::threshold(family);
    if test.passes(threshold) {
        return None;
    }
    Some(Failure::new(id, "breathing", format!("{tag}: {}", breathing_line(node, &test, threshold, family))))
}

/// A threshold as the night's line prints it: to five decimals without
/// trailing zeros (0.025, 0.00625), where the day check's three would print
/// 0.05 / 8 as 0.006.
fn threshold_figure(threshold: f64) -> String {
    format!("{threshold:.5}").trim_end_matches('0').trim_end_matches('.').to_string()
}

/// A room node's breathing test in the day check's words: its line for a
/// radar source (k/n outside the limit, the share within, P and the
/// threshold, here with the split it comes from), then the power it prints
/// beside it at that threshold, with its note where the power is weak
/// (vigil-day check.rs, check item 2). P has four decimals, the day's three
/// being too few beside a threshold of 0.00625.
fn breathing_line(node: &str, t: &LimitTest, threshold: f64, family: usize) -> String {
    let power = acceptance::breathing_power(t.n, threshold, POWER_AT_LOA_MULTIPLE);
    let note = if power < WEAK_POWER {
        format!(
            ": at n = {} this check does not test {node}'s accuracy; that rests on its limit's own validation (VALIDATED_LOA_BPM, docs/results/radar_vitals.md)",
            t.n
        )
    } else {
        String::new()
    };
    format!(
        "breathing, {node}: {}/{} outside {BREATHING_TOL_BPM} bpm ({:.1} % within); P(Binomial({}, {OUTSIDE_LOA_SHARE}) >= {}) = {:.4}, fails below {} ({BREATHING_ALPHA} split over {family} {}); power {power:.2} against errors at {POWER_AT_LOA_MULTIPLE} x its limit{note}",
        t.outside,
        t.n,
        100.0 * (t.n - t.outside) as f64 / t.n as f64,
        t.n,
        t.outside,
        t.p_value,
        threshold_figure(threshold),
        if family == 1 { "apartment" } else { "apartments" },
    )
}

fn first(events: &[&CareEvent], kind: EventKind, source_prefix: &str) -> Option<f32> {
    events
        .iter()
        .find(|e| e.kind == kind && e.source.starts_with(source_prefix))
        .map(|e| e.t)
}

/// Expected (kind, source prefix) sequence for a plan, in time order.
///
/// The walker out of reach (residents 1 and 3; walker delivery was descoped
/// on 2026-11-15): the room node alerts staff to it without calling them
/// (vigil-care rules.rs AidOutOfReach), the resident waits for it on the bed
/// edge and again standing, then walks without it, an Alarm (WalkingWithoutAid)
/// that calls a carer (vigil-care dispatch.rs: every Alarm calls). Resident
/// 1's fall comes on the walk back from the bathroom, after that carer has
/// come: the post-fall checks start at the fall, and the robot answers the
/// fall from its dock.
pub fn expected(plan: &NightPlan) -> Vec<(EventKind, &'static str)> {
    use EventKind as K;
    match &plan.kind {
        NightKind::Bathroom {
            fall_after_m: Some(_),
            ..
        } => vec![
            (K::SittingOnBedEdge, "ceiling-node"),
            (K::AidOutOfReach, "ceiling-node"),
            (K::BedExit, "ceiling-node"),
            (K::WalkingWithoutAid, "ceiling-node"),
            (K::StaffArrived, STAFF_APP),
            (K::Fall, "ceiling-node"),
            (K::RobotArrived, "robot"),
            (K::Resolved, STAFF_APP),
        ],
        NightKind::Bathroom { .. } if plan.aid_out_of_reach => vec![
            (K::SittingOnBedEdge, "ceiling-node"),
            (K::AidOutOfReach, "ceiling-node"),
            (K::BedExit, "ceiling-node"),
            (K::WalkingWithoutAid, "ceiling-node"),
            (K::StaffArrived, STAFF_APP),
            (K::Resolved, STAFF_APP),
        ],
        NightKind::Bathroom { .. } => vec![
            (K::SittingOnBedEdge, "ceiling-node"),
            (K::BedExit, "ceiling-node"),
        ],
        NightKind::LongBathroom => vec![
            (K::BedExit, "ceiling-node"),
            (K::LongBathroomStay, "ceiling-node"),
            (K::StaffArrived, STAFF_APP),
            (K::Resolved, STAFF_APP),
        ],
        NightKind::EdgeAndBack { .. } => vec![(K::SittingOnBedEdge, "ceiling-node")],
        NightKind::Wanders => vec![
            (K::BedExit, "ceiling-node"),
            (K::StaffArrived, STAFF_APP),
            (K::Resolved, STAFF_APP),
        ],
        // A routine night's alerts are whatever its routine brings (bed edges,
        // bed exits at night); its events are scored, not scripted.
        NightKind::SleepsThrough | NightKind::SitsUpInBed { .. } | NightKind::Routine => Vec::new(),
    }
}

/// Events that must not happen for a plan.
fn forbidden(plan: &NightPlan) -> Vec<EventKind> {
    use EventKind as K;
    match &plan.kind {
        NightKind::Bathroom {
            fall_after_m: Some(_),
            ..
        } => Vec::new(),
        NightKind::EdgeAndBack { .. } => vec![K::BedExit, K::Fall],
        _ => vec![K::Fall],
    }
}

/// Check the recording; returns the failures (empty = the story holds).
/// The acceptance rule, in words (recorded in `meta.acceptance`). Every number
/// in it is the check's own constant, formatted, never a literal: the text
/// once said 1.5 bpm while the check used VALIDATED_LOA_BPM (then 4.1).
pub fn rule() -> String {
    format!(
        "Scripted night: each apartment's alerts, robot and staff events happen in its plan's order and from the right source, quiet apartments raise no alert, nobody falls who is not meant to, a fall's alarm episode closes with the carer's post-fall checks (and the plan's scripted carer error, resolving before them, is refused by the room node), and everyone is back in bed at the end. Every night: the room nodes' uplinked episode records replay to their final episodes, no unplanned fall, every carer who kneels by a resident on the floor kneels at a free point beside her chest and, in the way of her sitting up, first stands aside to one (vigil-world kneel; one who finds no point fails the night), every robot errand ends (completed, or stood down with its reason; one still under way at the end only within its latest leg's time bound), and every room node's breathing estimates pass the day check's pre-registered test (vigil-radar acceptance; docs/results/day_breathing_check/day-check-rule.txt states it): the node has estimates, and with k of its n estimates more than {tol} bpm from the truth (the 95 % limits of agreement of the radar's simulated test split, docs/results/radar_vitals.md), P(Binomial(n, {share}) >= k) is at least {alpha} split over the apartments checked (those whose room node has estimates), as the day check splits it over its radar sources; and every room node ran with its walker calibration at every aid place (a commissioning run, with an aid place uncalibrated, is not publishable). Detection of the reference alerts is a score, not a condition.",
        tol = BREATHING_TOL_BPM,
        share = OUTSIDE_LOA_SHARE,
        alpha = BREATHING_ALPHA,
    )
}

/// One way a night failed the story: `key` names the apartment and the check
/// (`apt-7/breathing`), stable across runs, so a decided known finding
/// (`KNOWN_FINDINGS`) can be matched without reading the message.
#[derive(Clone, Debug, PartialEq)]
pub struct Failure {
    pub key: String,
    pub message: String,
}

impl Failure {
    fn new(scope: &str, check: &str, message: String) -> Failure {
        Failure { key: format!("{scope}/{check}"), message }
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// A story-check failure decided not to block a run: published in the run's
/// acceptance (`Acceptance.findings`) with its cause and owner. The check
/// itself is unchanged; any other failure, and the same check in any other
/// apartment, still fails the run.
pub struct KnownFinding {
    pub key: &'static str,
    pub cause: &'static str,
    pub owner: &'static str,
    pub decided: &'static str,
}

/// The room-node radar keeps reporting a rate through an apnoea and in the
/// transient after walking (VITALS-B; product work: withhold the rate and
/// report a breathing pause). Stage 1 runs the committed radar model; the
/// facet radar model (vitals-4) is held, so the finding says which it is.
const BREATHING_CAUSE: &str = "the room-node radar keeps reporting a rate during apnoeas and in the transient after \
     walking; product work: withhold the rate and report a breathing pause. Measured with the committed radar \
     model of the run's commit; the facet radar model (vitals-4) is held";

/// apt-5's room-node breathing (ROBOT-SENSORS' wing-r19c night: 71 of 79
/// within the limits, the same on the nights before robotsens-19b, so the
/// radar's, not the robot's): published as unexplained until the breathing
/// truth's apnoea windows (RespEvents) are in NightTruth to attribute it.
const APT5_BREATHING_CAUSE: &str = "cause not yet attributed (suspected the same apnoea rate-reporting defect as \
     apt-7/8); attribution once RespEvents are in NightTruth";

pub const KNOWN_FINDINGS: &[KnownFinding] = &[
    KnownFinding { key: "apt-1/breathing", cause: BREATHING_CAUSE, owner: "VITALS-B", decided: "engineering review, 2026-11-12" },
    KnownFinding { key: "apt-7/breathing", cause: BREATHING_CAUSE, owner: "VITALS-B", decided: "engineering review, 2026-11-12" },
    KnownFinding { key: "apt-8/breathing", cause: BREATHING_CAUSE, owner: "VITALS-B", decided: "engineering review, 2026-11-12" },
    KnownFinding { key: "apt-5/breathing", cause: APT5_BREATHING_CAUSE, owner: "VITALS-C", decided: "engineering review, 2026-11-13" },
];

/// The failures that block (not a known finding) and the known findings found.
pub fn split_known(failures: &[Failure]) -> (Vec<Failure>, Vec<AcceptanceFinding>) {
    let mut blocking = Vec::new();
    let mut known = Vec::new();
    for f in failures {
        match KNOWN_FINDINGS.iter().find(|k| k.key == f.key) {
            Some(k) => known.push(AcceptanceFinding {
                key: f.key.clone(),
                failure: f.message.clone(),
                cause: k.cause.into(),
                owner: k.owner.into(),
                decided: k.decided.into(),
            }),
            None => blocking.push(f.clone()),
        }
    }
    (blocking, known)
}

/// An apartment's events in the home recording, in time order.
fn apartment_events<'a>(rec: &'a WingRecording, id: &str) -> Vec<&'a CareEvent> {
    rec.events.iter().filter(|e| e.apartment_id.as_deref() == Some(id)).map(|e| &e.event).collect()
}

/// An apartment's robot errands, from its night log alone: the robot's events
/// and the legs its mission started, both stamped with the World's tick time.
/// Not from the home recording's copies of the events: those are rounded to
/// the millisecond (recorder::r3) and the legs are not, so a leg whose tick
/// time rounds up (the tick at 169.1 s is 169.09999 s in f32) would sort
/// before the start its own tick recorded and be lost to its errand.
pub fn log_errands(log: &ApartmentNightLog, run_end_s: f32) -> Vec<Errand> {
    let events: Vec<&CareEvent> = log.events.iter().collect();
    errands::errands(&errands::steps(&events, &log.robot_legs), run_end_s, errands::leg_bound_s)
}

/// Every apartment's robot errands (the night check's rows), from the night logs.
pub fn errands_of(logs: &HomeNightLog) -> Vec<(String, Vec<Errand>)> {
    logs.apartments.iter().map(|l| (l.apartment_id.clone(), log_errands(l, logs.duration_s))).collect()
}

/// The key of the failure a commissioning run with uncalibrated aid places
/// fails with (`check`): never a known finding, so it always blocks.
pub const COMMISSIONING: &str = "home/commissioning";

/// The check a carer's kneel with no free point beside her chest fails
/// (staff.rs `KneelRecord::fallback`), keyed `apt-N/carer-kneel`.
pub const CARER_KNEEL: &str = "carer-kneel";

/// `check`'s kneel failures: every carer's kneel by a resident on the floor
/// is at a free point beside her chest (#254). One who found none knelt where
/// they stood, and one who found no point to stand aside at for her to sit up
/// stayed where they knelt: each fails `CARER_KNEEL`, with the run's line.
pub fn kneel_failures(kneels: &[(String, crate::staff::KneelRecord)]) -> Vec<Failure> {
    let mut fail = Vec::new();
    for (apt, k) in kneels {
        if k.fallback.is_some() {
            fail.push(Failure::new(apt, CARER_KNEEL, format!("{apt}: no free kneel point beside the resident's chest: {}", k.line())));
        } else if k.sit_up.as_ref().is_some_and(|s| s.fallback.is_some()) {
            fail.push(Failure::new(apt, CARER_KNEEL, format!("{apt}: no room made for the resident to sit up: {}", k.line())));
        }
    }
    fail
}

/// Check a run; returns the failures (empty = the night holds).
/// `motion`: per apartment id, the motion rule's faults on its 10 Hz
/// recording (`motion`); apartments a run kept no frames of are not listed.
/// `uncalibrated`: the aid places the room nodes ran without their
/// calibration (`HomeRun::uncalibrated_aid_places`, what the run's manifest
/// lists): any one fails the run, which is not publishable.
/// `kneels`: every carer's kneel by a resident on the floor (`HomeRun::
/// kneels`): one with no free point beside her chest fails (`CARER_KNEEL`),
/// as does one who found no point to stand aside at for her to sit up.
pub fn check(
    rec: &WingRecording,
    logs: &HomeNightLog,
    plans: &[NightPlan],
    motion: &[(String, Vec<MotionFault>)],
    uncalibrated: &[UncalibratedAidPlace],
    kneels: &[(String, crate::staff::KneelRecord)],
) -> Vec<Failure> {
    let mut fail = kneel_failures(kneels);
    // A commissioning run's room nodes ran some aid places on the elsewhere
    // bound, uncorrected (vigil-world place_bounds): not the product as
    // installed, so not a night to publish, whatever else it shows.
    if let Some(line) = commissioning_refusal(uncalibrated) {
        fail.push(Failure { key: COMMISSIONING.into(), message: line });
    }
    // The room nodes' uplinked records, replayed in order, end as their episodes.
    let key = |e: &AlarmEpisode| (e.apartment_id.clone(), e.boot, e.boot_nonce, e.id);
    let mut replayed = EpisodeUpdate::replay(&rec.episode_updates);
    let mut recorded = rec.episodes.clone();
    replayed.sort_by_key(key);
    recorded.sort_by_key(key);
    if replayed != recorded {
        fail.push(Failure::new(
            "home",
            "episode-replay",
            format!(
                "the {} episode updates do not replay to the {} recorded episodes",
                rec.episode_updates.len(),
                rec.episodes.len()
            ),
        ));
    }
    // The room nodes' breathing (breathing_failure): BREATHING_ALPHA split
    // over this night's apartments whose room node has estimates.
    let estimates = node_estimates(rec, logs);
    let family = breathing_family(&estimates);
    for (i, apt) in rec.apartments.iter().enumerate() {
        let log = logs.apartments.iter().find(|l| l.apartment_id == apt.id);
        let plan = &plans[i];
        let tag = format!("{} ({})", apt.id, plan.summary());
        let events = apartment_events(rec, &apt.id);
        let id = apt.id.as_str();
        // Every robot errand ends within its bounds or with a reason, read from
        // the night log, on the World's tick clock: the same clock as the legs.
        // The home recording's copies are rounded (story::log_errands).
        match log {
            Some(log) => {
                for e in log_errands(log, logs.duration_s).iter().filter(|e| e.fails()) {
                    fail.push(Failure::new(id, "robot-errand", format!("{tag}: robot {}", e.line(errands::leg_bound_s))));
                }
            }
            None => fail.push(Failure::new(id, "night-log", format!("{tag}: no night log, so its robot errands cannot be checked"))),
        }
        // Nobody and nothing jumps (#79): each fault of the motion rule.
        if let Some((_, faults)) = motion.iter().find(|(a, _)| a == id) {
            for f in faults {
                fail.push(Failure::new(id, &format!("motion-{}", f.what), format!("{tag}: {}", f.line())));
            }
        }
        let mut prev = f32::MIN;
        for (kind, src) in expected(plan) {
            match first(&events, kind, src) {
                Some(t) if t + 1e-3 >= prev => prev = t,
                Some(t) => fail.push(Failure::new(
                    id,
                    &format!("order-{kind:?}"),
                    format!("{tag}: {kind:?} at {t:.1} s is out of order (after {prev:.1} s expected)"),
                )),
                None => fail.push(Failure::new(id, &format!("missing-{kind:?}"), format!("{tag}: no {kind:?} from {src}"))),
            }
        }
        for kind in forbidden(plan) {
            if let Some(t) = first(&events, kind, "") {
                fail.push(Failure::new(id, &format!("unexpected-{kind:?}"), format!("{tag}: unexpected {kind:?} at {t:.1} s")));
            }
        }
        let routine = plan.kind == NightKind::Routine;
        if expected(plan).is_empty() && !routine {
            for e in events
                .iter()
                .filter(|e| e.severity != Severity::Info && e.kind != EventKind::StateChanged)
            {
                fail.push(Failure::new(
                    id,
                    &format!("quiet-{:?}", e.kind),
                    format!("{tag}: quiet night, but {:?} at {:.1} s from {}", e.kind, e.t, e.source),
                ));
            }
        }
        // A fall's episode closes with the carer's post-fall checks; the plan's
        // scripted carer error [D] shows as the node's refusal on it.
        let episodes: Vec<_> = log.map(|l| l.episodes.iter().filter(|e| e.raised.iter().any(|r| r.kind == EventKind::Fall)).collect()).unwrap_or_default();
        for e in &episodes {
            if e.post_fall.is_none() || e.resolved_by.is_none() {
                fail.push(Failure::new(
                    id,
                    "post-fall-checks",
                    format!("{tag}: the fall's episode {} closed without the post-fall checks ({:?})", e.id, e.resolution),
                ));
            }
        }
        if plan.carer_error.is_some() {
            let refused = episodes.iter().flat_map(|e| &e.refused).any(|r| r.reason == vigil_core::care::PostFallChecks::MISSING);
            if episodes.is_empty() {
                // Its precondition failed: there was no fall alarm to resolve early.
                fail.push(Failure::new(
                    id,
                    "scripted-error",
                    format!("{tag}: the scripted carer error (Resolve before the post-fall checks) did not happen: the room node raised no Fall alarm"),
                ));
            } else if !refused {
                fail.push(Failure::new(
                    id,
                    "scripted-error",
                    format!("{tag}: the scripted carer error (Resolve before the post-fall checks) was not refused"),
                ));
            }
        }
        // A routine night ends at 07:00, when residents may already be up.
        if !routine {
            let state = log.and_then(|l| l.truth.states.last()).map(|s| s.state);
            if state != Some(PersonState::LyingInBed) {
                fail.push(Failure::new(id, "back-in-bed", format!("{tag}: not back in bed at the end ({state:?})")));
            }
        }
        // The room node's breathing, by the day check's test over the night's family.
        fail.extend(breathing_failure(id, &tag, &apt.ceiling_node_id, &estimates[i], family));
    }
    fail
}

/// The acceptance record of a checked run: the blocking failures, and the
/// known findings with their cause and owner (`KNOWN_FINDINGS`).
pub fn acceptance(rec: &WingRecording, failures: &[Failure]) -> Acceptance {
    let (blocking, findings) = split_known(failures);
    let failures: Vec<String> = blocking.iter().map(|f| f.message.clone()).collect();
    let reference_alerts = rec.summaries.iter().map(|s| s.detection.len() as u32).sum();
    let detected = rec.summaries.iter().map(|s| s.detection.iter().filter(|d| d.detected_t.is_some()).count() as u32).sum();
    let not_detectable =
        rec.summaries.iter().map(|s| s.detection.iter().filter(|d| d.not_detectable.is_some()).count() as u32).sum();
    Acceptance {
        rule: rule(),
        passed: failures.is_empty(),
        failures,
        reference_alerts,
        detected,
        false_alerts: rec.summaries.iter().map(|s| s.false_alerts).sum(),
        not_detectable,
        findings,
    }
}

/// True events the room nodes did not detect though they could (scores, not
/// story failures: the recording shows them, and `ApartmentSummary.detection`
/// records them).
pub fn misses(rec: &WingRecording) -> Vec<String> {
    rec.summaries
        .iter()
        .flat_map(|s| {
            s.detection
                .iter()
                .filter(|d| d.detected_t.is_none() && d.not_detectable.is_none())
                .map(move |d| format!("{}: true {:?} at {:.1} s not detected by the room node", s.apartment_id, d.kind, d.true_t))
        })
        .collect()
}

/// True events no installed device can detect, with why (not misses).
pub fn not_detectable(rec: &WingRecording) -> Vec<String> {
    rec.summaries
        .iter()
        .flat_map(|s| {
            s.detection.iter().filter_map(move |d| {
                let why = d.not_detectable.as_ref()?;
                Some(format!("{}: true {:?} at {:.1} s is not detectable: {why}", s.apartment_id, d.kind, d.true_t))
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Residents 1 and 3, their walkers out of reach, expect the sequences of
    /// CAREHOME's scripted-night spec (B45; engineering review, 2026-11-19): the
    /// unaided walk's Alarm and its carer, and resident 1's fall after them.
    #[test]
    fn the_walker_out_of_reach_nights_expect_the_unaided_walk_and_its_carer() {
        let plans = crate::plan::tonight();
        let of = |n: u32| expected(plans.iter().find(|p| p.profile.number == n).expect("on tonight's roster"));
        let walks_without_it = [
            (EventKind::SittingOnBedEdge, "ceiling-node"),
            (EventKind::AidOutOfReach, "ceiling-node"),
            (EventKind::BedExit, "ceiling-node"),
            (EventKind::WalkingWithoutAid, "ceiling-node"),
            (EventKind::StaffArrived, STAFF_APP),
        ];
        let mut one = walks_without_it.to_vec();
        one.extend([(EventKind::Fall, "ceiling-node"), (EventKind::RobotArrived, "robot"), (EventKind::Resolved, STAFF_APP)]);
        assert_eq!(of(1), one);
        let mut three = walks_without_it.to_vec();
        three.push((EventKind::Resolved, STAFF_APP));
        assert_eq!(of(3), three);
    }

    #[test]
    fn every_number_the_rule_states_is_the_checks_own_constant() {
        // Every number in the text, in order (a digit run with an optional decimal part).
        let text = rule();
        let mut numbers = Vec::new();
        let mut cur = String::new();
        for c in text.chars().chain(std::iter::once(' ')) {
            if c.is_ascii_digit() || (c == '.' && !cur.is_empty() && !cur.contains('.')) {
                cur.push(c);
            } else if !cur.is_empty() {
                numbers.push(cur.trim_end_matches('.').parse::<f32>().unwrap());
                cur.clear();
            }
        }
        // "more than {tol} bpm", "95 %" naming the limits of agreement,
        // "Binomial(n, {share})" and "at least {alpha} split over".
        assert_eq!(numbers, [BREATHING_TOL_BPM, 95.0, OUTSIDE_LOA_SHARE as f32, BREATHING_ALPHA as f32], "{text}");
        assert_eq!(BREATHING_TOL_BPM, vigil_radar::breathing::VALIDATED_LOA_BPM);
        assert!(text.contains(&format!("more than {BREATHING_TOL_BPM} bpm from the truth")), "{text}");
        assert!(
            text.contains(&format!(
                "P(Binomial(n, {OUTSIDE_LOA_SHARE}) >= k) is at least {BREATHING_ALPHA} split over the apartments checked (those whose room node has estimates), as the day check splits it over its radar sources"
            )),
            "{text}"
        );
        assert!(text.contains("the day check's pre-registered test (vigil-radar acceptance; docs/results/day_breathing_check/day-check-rule.txt states it)"), "{text}");
        assert!(text.contains("the node has estimates"), "{text}");
    }

    const TAG: &str = "apt-4 (Sleeps through)";
    const NODE: &str = "ceiling-node-4";
    /// The wing's eight apartments, each with estimates.
    const WING: usize = 8;

    /// n estimates of which `outside` are 6 bpm off and the rest on the truth.
    fn estimates(n: usize, outside: usize) -> Vec<(f32, f32)> {
        (0..n).map(|i| (if i < outside { 21.0 } else { 15.0 }, 15.0)).collect()
    }

    /// The night's family comes from the apartments checked, as the day
    /// check's comes from its radar sources: a two-apartment night is tested
    /// at 0.05 / 2 = 0.025, the wing's eight at 0.05 / 8 = 0.00625, and an
    /// apartment whose node has no estimates (it fails as breathing-none) is
    /// not in the family. The split decides: 3 of 9 outside (P = 0.0084)
    /// fails on the two-apartment night and passes on the wing's.
    #[test]
    fn the_threshold_is_alpha_split_over_the_apartments_checked() {
        let night = |apartments: usize| vec![estimates(9, 1); apartments];
        let (two, eight) = (breathing_family(&night(2)), breathing_family(&night(8)));
        assert_eq!((two, eight), (2, 8));
        assert_eq!((acceptance::threshold(two), acceptance::threshold(eight)), (0.025, 0.00625));
        let mut one_silent = night(8);
        one_silent[3].clear();
        assert_eq!(breathing_family(&one_silent), 7);
        assert_eq!(breathing_family(&[]), 0);
        assert_eq!(BREATHING_ALPHA, 0.05);
        assert_eq!(BREATHING_TOL_BPM, acceptance::RadarSource::Ceiling.validated_loa_bpm());
        let f = breathing_failure("apt-4", TAG, NODE, &estimates(9, 3), two).expect("3 of 9 fails at 0.025");
        assert_eq!(
            f.message,
            "apt-4 (Sleeps through): breathing, ceiling-node-4: 3/9 outside 4.1 bpm (66.7 % within); \
             P(Binomial(9, 0.05) >= 3) = 0.0084, fails below 0.025 (0.05 split over 2 apartments); power 0.24 against errors \
             at 1.5 x its limit: at n = 9 this check does not test ceiling-node-4's accuracy; that rests on its limit's own \
             validation (VALIDATED_LOA_BPM, docs/results/radar_vitals.md)"
        );
        assert_eq!(breathing_failure("apt-4", TAG, NODE, &estimates(9, 3), eight), None, "3 of 9 passes at 0.00625");
        assert_eq!(threshold_figure(acceptance::threshold(7)), "0.00714");
        assert_eq!(threshold_figure(acceptance::threshold(1)), "0.05");
    }

    /// The showcase night's apt-4 (8 of 9 within 4.1, ledger N-56), which the
    /// 90 % share failed: one outlier of nine is what a pipeline at its limit
    /// leaves 37 % of the time, so it passes.
    #[test]
    fn nine_estimates_with_one_outside_pass() {
        assert_eq!(format!("{:.3}", acceptance::p_value(9, 1)), "0.370");
        for family in [2, WING] {
            assert_eq!(breathing_failure("apt-4", TAG, NODE, &estimates(9, 1), family), None);
            assert_eq!(breathing_failure("apt-4", TAG, NODE, &estimates(9, 2), family), None, "P(Binomial(9, 0.05) >= 2) = 0.071");
        }
    }

    /// A count whose P is below the wing's 0.00625 fails, with the day
    /// check's line and the power line it prints beside it; at n = 9 the
    /// power is weak and the line says so, as the day check's does for its
    /// robot head radar. The figures by hand, at 0.00625: at n = 9 the first
    /// failing count is 4 (P 0.00064; 3 gives 0.0084), at n = 99 it is 12
    /// (P 0.0039; 11 gives 0.0107); each estimate of a pipeline at 1.5 x its
    /// limit is outside with q = 0.1913, so the power is
    /// P(Binomial(9, q) >= 4) = 0.075 and P(Binomial(99, q) >= 12) = 0.977.
    #[test]
    fn a_count_whose_p_falls_below_the_threshold_fails_with_the_day_checks_line() {
        let f = breathing_failure("apt-4", TAG, NODE, &estimates(9, 4), WING).expect("4 of 9 outside fails");
        assert_eq!(f.key, "apt-4/breathing");
        assert_eq!(
            f.message,
            "apt-4 (Sleeps through): breathing, ceiling-node-4: 4/9 outside 4.1 bpm (55.6 % within); \
             P(Binomial(9, 0.05) >= 4) = 0.0006, fails below 0.00625 (0.05 split over 8 apartments); power 0.07 against \
             errors at 1.5 x its limit: at n = 9 this check does not test ceiling-node-4's accuracy; that rests on its \
             limit's own validation (VALIDATED_LOA_BPM, docs/results/radar_vitals.md)"
        );
        // At n = 99 the power is strong: the line has no note.
        let f = breathing_failure("apt-4", TAG, NODE, &estimates(99, 12), WING).expect("12 of 99 outside fails");
        assert_eq!(
            f.message,
            "apt-4 (Sleeps through): breathing, ceiling-node-4: 12/99 outside 4.1 bpm (87.9 % within); \
             P(Binomial(99, 0.05) >= 12) = 0.0039, fails below 0.00625 (0.05 split over 8 apartments); power 0.98 against \
             errors at 1.5 x its limit"
        );
        assert!(acceptance::breathing_power(99, acceptance::threshold(WING), POWER_AT_LOA_MULTIPLE) >= WEAK_POWER);
        assert_eq!(breathing_failure("apt-4", TAG, NODE, &estimates(99, 11), WING), None, "11 of 99: P = 0.0107");
    }

    #[test]
    fn no_estimates_fail_as_breathing_none() {
        let f = breathing_failure("apt-4", TAG, NODE, &[], WING).expect("no estimates fails");
        assert_eq!((f.key.as_str(), f.message.as_str()), ("apt-4/breathing-none", "apt-4 (Sleeps through): no breathing estimates from ceiling-node-4"));
    }

    /// The boundary is outside_limit's, in f32 and strict: an estimate exactly
    /// BREATHING_TOL_BPM from the truth is within, the next f32 beyond it is
    /// outside, and that one estimate turns 3 of 9 (a pass on the wing) into
    /// 4 of 9 (a fail).
    #[test]
    fn the_boundary_is_outside_limits_f32_rule() {
        let truth = 12.0f32;
        let at = truth - BREATHING_TOL_BPM;
        assert_eq!((at - truth).abs(), BREATHING_TOL_BPM, "exactly at the limit in f32");
        let beyond = f32::from_bits(at.to_bits() - 1);
        assert!(!acceptance::outside_limit(at, truth, BREATHING_TOL_BPM) && acceptance::outside_limit(beyond, truth, BREATHING_TOL_BPM));
        let with = |last: f32| {
            let mut e = estimates(8, 3);
            e.push((last, truth));
            e
        };
        assert_eq!(breathing_failure("apt-4", TAG, NODE, &with(at), WING), None, "3 of 9 outside");
        let f = breathing_failure("apt-4", TAG, NODE, &with(beyond), WING).expect("4 of 9 outside");
        assert!(f.message.contains(": 4/9 outside 4.1 bpm"), "{}", f.message);
        // Decimal 4.1 apart, but 19.1 - 15.0 is 4.1000004 in f32, beyond 4.1f32 (4.0999999).
        assert!(acceptance::outside_limit(19.1, 15.0, BREATHING_TOL_BPM));
    }

    /// The nights' breathing figures before N-56's fix, under the test on
    /// the wing's eight apartments (0.00625): of the ledger's (N-56), the
    /// showcase night's apt-4 passes and its apt-5 fails; the routine night
    /// wing-rw-d5-0220's apt-3 fails and its apt-4 passes; the published wing
    /// night's apt-7 and apt-8 (its known findings,
    /// web/public/recordings/wing_night.json.gz) still fail.
    #[test]
    fn the_nights_figures_before_n_56_under_the_test() {
        for (night, within, n, fails) in [
            ("showcase apt-4", 8, 9, false),
            ("showcase apt-5", 87, 99, true),
            ("wing-rw-d5-0220 apt-3", 45, 55, true),
            ("wing-rw-d5-0220 apt-4", 43, 50, false),
            ("published apt-7", 86, 101, true),
            ("published apt-8", 77, 89, true),
        ] {
            let p = acceptance::p_value(n, n - within);
            eprintln!("{night}: {}/{n} outside, P = {p:.4}", n - within);
            assert_eq!(breathing_failure("apt", TAG, NODE, &estimates(n, n - within), WING).is_some(), fails, "{night}: P = {p}");
        }
    }

    #[test]
    fn only_the_decided_findings_are_published_instead_of_failing() {
        let f = |key: &str| Failure { key: key.into(), message: format!("{key} failed") };
        let (blocking, known) = split_known(&[f("apt-7/breathing"), f("apt-2/breathing"), f("apt-1/missing-Fall")]);
        assert_eq!(known.len(), 1);
        assert_eq!((known[0].key.as_str(), known[0].owner.as_str()), ("apt-7/breathing", "VITALS-B"));
        assert!(known[0].cause.contains("apnoea"));
        // The same check in another apartment, and every other check, still block.
        assert_eq!(blocking.iter().map(|b| b.key.as_str()).collect::<Vec<_>>(), ["apt-2/breathing", "apt-1/missing-Fall"]);
        // apt-5's is its own finding, unexplained, not folded into apt-7/8's.
        let (_, known) = split_known(&[f("apt-5/breathing")]);
        assert_eq!((known[0].owner.as_str(), known[0].decided.as_str()), ("VITALS-C", "engineering review, 2026-11-13"));
        assert!(known[0].cause.starts_with("cause not yet attributed") && known[0].cause != BREATHING_CAUSE);
        // Every decided finding names an apartment and a check, an owner and who decided.
        for k in KNOWN_FINDINGS {
            assert!(k.key.split_once('/').is_some_and(|(a, c)| a.starts_with("apt-") && !c.is_empty()), "{}", k.key);
            assert!(!k.owner.is_empty() && !k.decided.is_empty());
        }
    }

    /// A commissioning run's failure is never a decided finding: it always
    /// blocks, and the acceptance rule says so.
    #[test]
    fn a_commissioning_run_always_blocks() {
        let f = Failure { key: COMMISSIONING.into(), message: "commissioning run: …; not publishable".into() };
        let (blocking, known) = split_known(std::slice::from_ref(&f));
        assert_eq!((blocking, known.len()), (vec![f], 0));
        assert!(KNOWN_FINDINGS.iter().all(|k| k.key != COMMISSIONING));
        assert!(rule().contains("commissioning run") && rule().contains("not publishable"), "{}", rule());
    }

    /// A carer's kneel (#254): one at a free point beside her chest, and one
    /// who then stood aside or stayed for her to sit up, pass. One who knelt
    /// where they stood (no free point), or stayed where they knelt for want of
    /// a point to stand aside at, fails `apt-N/carer-kneel` with the run's
    /// line. It is never a known finding, so it always blocks, and the
    /// acceptance rule says so.
    #[test]
    fn a_kneel_with_no_free_point_fails_the_night_and_always_blocks() {
        use crate::staff::{KneelRecord, SitUpRecord};
        let beside = KneelRecord {
            t: 334.1,
            staff: "staff-1".into(),
            resident: "resident-1".into(),
            from: [4.2, 2.46],
            from_yaw: 1.57,
            at: [4.0, 3.23],
            yaw: 2.31,
            chest: Some([4.5, 3.6]),
            out_m: 0.65,
            side: -1.0,
            off_deg: 0.0,
            turn_deg: 90.0,
            clear_m: 0.167,
            walk_m: 0.8,
            knelt_t: Some(334.1),
            given_up: None,
            fallback: None,
            sit_up: None,
        };
        let sat_up = |fallback: Option<String>| SitUpRecord { t: 394.1, aside: None, out_m: 0.65, side: -1.0, off_deg: 0.0, turn_deg: 90.0, clear_m: 0.15, walk_m: 0.0, room_t: Some(394.1), fallback };
        let stayed = KneelRecord { sit_up: Some(sat_up(None)), ..beside.clone() };
        let aside = KneelRecord { sit_up: Some(SitUpRecord { aside: Some(([3.5, 3.16], 0.3)), walk_m: 0.5, room_t: Some(395.0), ..sat_up(None) }), ..beside.clone() };
        let no_point = KneelRecord { fallback: Some("no point beside her chest in 210 tried: 56 her body (LyingOnFloor)".into()), clear_m: 0.003, ..beside.clone() };
        let no_room = KneelRecord { sit_up: Some(sat_up(Some("no point beside her chest in 238 tried: 61 her body (SittingOnFloor)".into()))), ..beside.clone() };
        let at = |k: &KneelRecord| vec![("apt-1".to_string(), k.clone())];
        for ok in [&beside, &stayed, &aside] {
            assert_eq!(kneel_failures(&at(ok)), vec![], "{}", ok.line());
        }
        for (bad, says) in [(&no_point, "no free kneel point beside the resident's chest: "), (&no_room, "no room made for the resident to sit up: ")] {
            let f = kneel_failures(&at(bad));
            assert_eq!(f.len(), 1, "{f:?}");
            assert_eq!(f[0].key, format!("apt-1/{CARER_KNEEL}"));
            assert!(f[0].message.starts_with(&format!("apt-1: {says}")) && f[0].message.ends_with(&bad.line()), "{}", f[0].message);
            let (blocking, known) = split_known(&f);
            assert_eq!((blocking.len(), known.len()), (1, 0));
        }
        assert!(KNOWN_FINDINGS.iter().all(|k| !k.key.ends_with(CARER_KNEEL)));
        assert!(rule().contains("kneels at a free point beside her chest") && rule().contains("one who finds no point fails the night"), "{}", rule());
    }
}
