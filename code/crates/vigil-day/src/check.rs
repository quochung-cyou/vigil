//! `vigil_day --check`: verify the day before it is written.

use crate::episode::Episode;
use crate::timeline::{clock, coverage_error, DAY_S};
use crate::{episode, Day};
use vigil_contract::{BreathingSample, EventKind, Severity, VisitKind};
use vigil_radar::acceptance::{self, RadarSource};
// The breathing check's test is vigil-radar's acceptance module: one
// implementation, which the ceiling gate's selection runs too
// (vigil-vitals-lab gate). Its names stay reachable from here.
pub use vigil_radar::acceptance::{binomial_upper_tail, BREATHING_ALPHA, OUTSIDE_LOA_SHARE};

/// A ceiling node's breathing estimate counts as good within this of truth,
/// bpm: the ceiling radar's measured 95 % limits of agreement (vigil-radar
/// VALIDATED_LOA_BPM).
pub const BREATHING_TOLERANCE_BPM: f32 = vigil_world::radar_link::VALIDATED_LOA_BPM;
/// The robot's head radar's, bpm (vigil-radar HEAD_VALIDATED_LOA_BPM).
pub const HEAD_BREATHING_TOLERANCE_BPM: f32 = vigil_radar::breathing::HEAD_VALIDATED_LOA_BPM;

/// The radar a breathing sample's source id names (the room's ids:
/// `ceiling-node-*` and `robot-*`). None: a source with no validated limit.
pub fn radar_source(source: &str) -> Option<RadarSource> {
    if source.starts_with("ceiling-node") {
        Some(RadarSource::Ceiling)
    } else if source.starts_with("robot") {
        Some(RadarSource::Head)
    } else {
        None
    }
}

/// A breathing sample's radar by its source id, and that radar's validated
/// limit: the ceiling nodes or the robot's head radar. None: a source with
/// no validated limit (the check fails on it).
pub fn breathing_source(source: &str) -> Option<(&'static str, f32)> {
    radar_source(source).map(|r| match r {
        RadarSource::Ceiling => ("ceiling nodes", BREATHING_TOLERANCE_BPM),
        RadarSource::Head => ("robot head radar", HEAD_BREATHING_TOLERANCE_BPM),
    })
}

// The power line (breathing_power, POWER_AT_LOA_MULTIPLE, WEAK_POWER) is
// vigil-radar's acceptance module's too, moved there with its bodies
// unchanged, so the breath-pause selection (vigil-vitals-lab pause) computes
// the power this check prints with the same code. Its names stay reachable
// from here.
pub use vigil_radar::acceptance::{breathing_power, POWER_AT_LOA_MULTIPLE, WEAK_POWER};
#[cfg(test)]
use vigil_radar::acceptance::{erfc, Z_95};

/// One radar source's breathing estimates judged against its validated limit.
#[derive(Clone, Debug, PartialEq)]
pub struct SourceVerdict {
    pub name: &'static str,
    pub loa_bpm: f32,
    pub n: usize,
    /// Estimates more than `loa_bpm` from truth.
    pub outside: usize,
    /// P(Binomial(n, OUTSIDE_LOA_SHARE) >= outside).
    pub p_value: f64,
}

/// The breathing check by the rule: per radar source, the chance that a
/// pipeline at its validated limits would leave this many estimates
/// outside them; the check fails if any is below BREATHING_ALPHA / k, k the
/// number of sources with estimates. Returns the verdicts, the threshold,
/// and the estimates from sources with no validated limit.
pub fn breathing_verdicts<'a>(samples: impl Iterator<Item = &'a BreathingSample>) -> (Vec<SourceVerdict>, f64, usize) {
    let mut verdicts: Vec<SourceVerdict> = Vec::new();
    let mut unknown = 0;
    for b in samples {
        let Some((name, loa_bpm)) = breathing_source(&b.source) else {
            unknown += 1;
            continue;
        };
        let i = match verdicts.iter().position(|v| v.name == name) {
            Some(i) => i,
            None => {
                verdicts.push(SourceVerdict { name, loa_bpm, n: 0, outside: 0, p_value: 1.0 });
                verdicts.len() - 1
            }
        };
        verdicts[i].n += 1;
        verdicts[i].outside += usize::from(acceptance::outside_limit(b.rate_bpm, b.truth_bpm, loa_bpm));
    }
    for v in &mut verdicts {
        v.p_value = acceptance::p_value(v.n, v.outside);
    }
    let threshold = acceptance::threshold(verdicts.len());
    (verdicts, threshold, unknown)
}
/// Resident 1's Fall alarm in the day must be within this of the episode's
/// Fall alarm (episode start + its t, read from the run), seconds.
pub const FALL_TOLERANCE_S: f64 = 1.0;
/// The day file must stay below 4 MB (SI) for the website.
pub const MAX_JSON_BYTES: usize = 4_000_000;

#[derive(Default)]
pub struct Report {
    pub lines: Vec<String>,
    pub failures: Vec<String>,
}

impl Report {
    fn expect(&mut self, ok: bool, msg: String) {
        self.lines
            .push(format!("{} {msg}", if ok { "[ok]  " } else { "[FAIL]" }));
        if !ok {
            self.failures.push(msg);
        }
    }

    fn info(&mut self, msg: String) {
        self.lines.push(format!("       {msg}"));
    }

    pub fn passed(&self) -> bool {
        self.failures.is_empty()
    }
}

/// Error statistics of a group of breathing samples.
struct ErrStats {
    n: usize,
    good: usize,
    mean_abs: f32,
    max_abs: f32,
}

/// A sample's validated limit, bpm (its radar's; the ceiling's for an unknown source).
fn loa_of(b: &BreathingSample) -> f32 {
    breathing_source(&b.source).map_or(BREATHING_TOLERANCE_BPM, |s| s.1)
}

fn err_stats<'a>(it: impl Iterator<Item = &'a BreathingSample>) -> ErrStats {
    let errs: Vec<(f32, f32)> = it.map(|b| ((b.rate_bpm - b.truth_bpm).abs(), loa_of(b))).collect();
    let n = errs.len();
    ErrStats {
        n,
        good: errs.iter().filter(|(e, loa)| e <= loa).count(),
        mean_abs: if n > 0 {
            errs.iter().map(|e| e.0).sum::<f32>() / n as f32
        } else {
            0.0
        },
        max_abs: errs.iter().map(|e| e.0).fold(0.0, f32::max),
    }
}

fn describe(name: &str, loa_bpm: f32, s: &ErrStats) -> String {
    format!(
        "{name}: {}/{} within {loa_bpm} bpm, mean |error| {:.2} bpm, max {:.2} bpm",
        s.good, s.n, s.mean_abs, s.max_abs
    )
}

/// Check item 9 from the website's episode file (its path and how it
/// compared, `compare_episode_file`), or None when it was not found. A
/// missing file fails (audit A-22): the day would otherwise be written
/// without being compared with what the site plays for resident 1.
fn episode_file_item(compared: Option<(&str, Result<String, String>)>) -> (bool, String) {
    match compared {
        Some((path, res)) => {
            let ok = res.is_ok();
            let detail = res.unwrap_or_else(|e| format!("{e}; rerun vigil_record --out {path}"));
            (ok, format!("website episode {path} matches this run: {detail}"))
        }
        None => (false, "website episode file not found: the day is not compared with what the site plays (vigil_day --episode PATH)".into()),
    }
}

/// Compare the website's episode file with the episode run here: same start,
/// same frame count, same events. Ok(summary) or Err(first difference).
pub fn compare_episode_file(ep: &Episode, json: &str) -> Result<String, String> {
    let file: serde_json::Value =
        serde_json::from_str(json).map_err(|e| format!("not JSON: {e}"))?;
    let start = file["meta"]["startClockS"].as_f64();
    if start != Some(ep.start_s) {
        return Err(format!(
            "starts at {start:?} s, the run at {} s",
            ep.start_s
        ));
    }
    let frames = file["frames"].as_array().map_or(0, |f| f.len());
    if frames != ep.recording.frames.len() {
        return Err(format!(
            "{frames} frames, the run {}",
            ep.recording.frames.len()
        ));
    }
    // Through JSON text, as the file was: `to_value` would widen each f32 to
    // f64 (136.9 -> 136.89999...), while the file's "136.9" parses as 136.9.
    let text = serde_json::to_string(&ep.recording.events).map_err(|e| e.to_string())?;
    let ours: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let theirs = &file["events"];
    if *theirs != ours {
        let fall = |v: &serde_json::Value| {
            v.as_array()
                .and_then(|a| a.iter().find(|e| e["kind"] == "Fall"))
                .and_then(|e| e["t"].as_f64())
                .map_or("no fall".to_string(), |t| format!("fall at t = {t:.1} s"))
        };
        return Err(format!(
            "events differ (file: {}; this run: {})",
            fall(theirs),
            fall(&ours)
        ));
    }
    Ok(format!(
        "{frames} frames, {} identical events",
        ep.recording.events.len()
    ))
}

/// Verify the day. `json` is the day file about to be written;
/// `episode_file` is the website's copy of the episode (path and contents),
/// if available.
pub fn run(day: &Day, json: &str, episode_file: Option<(&str, &str)>) -> Report {
    let json_bytes = json.len();
    let mut r = Report::default();
    let rec = &day.recording;
    let ep = &day.episode;

    // 1. Every timeline tiles [0, 86400) exactly.
    let bad: Vec<String> = rec
        .residents
        .iter()
        .filter_map(|res| {
            let iv = res
                .timeline
                .iter()
                .map(|s| (s.start_s as f64, s.end_s as f64));
            coverage_error(iv, 0.0, DAY_S as f64).map(|e| format!("{}: {e}", res.info.id))
        })
        .collect();
    r.expect(
        bad.is_empty(),
        format!(
            "timelines of all {} residents cover exactly [0, 86400) s{}",
            rec.residents.len(),
            if bad.is_empty() {
                String::new()
            } else {
                format!(": {}", bad.join("; "))
            }
        ),
    );

    // 2. Breathing against the simulator's truth, by origin.
    let all: Vec<&BreathingSample> = rec
        .residents
        .iter()
        .flat_map(|res| res.breathing.iter())
        .collect();
    let from_episode =
        |b: &BreathingSample| b.resident_id == episode::RESIDENT_ID && ep.contains(b.t as f64);
    // Per radar source, against its own validated limit: fails only if a
    // pipeline at those limits would rarely leave this many outside (the rule).
    let (verdicts, threshold, unknown) = breathing_verdicts(all.iter().copied());
    r.expect(!verdicts.is_empty(), format!("breathing: {} estimates from a radar with a validated limit", all.len() - unknown));
    r.expect(unknown == 0, format!("breathing: {unknown} estimates from sources with no validated limit"));
    for v in &verdicts {
        r.expect(
            v.p_value >= threshold,
            format!(
                "breathing, {}: {}/{} outside {} bpm ({:.1} % within); P(Binomial({}, {OUTSIDE_LOA_SHARE}) >= {}) = {:.3}, fails below {:.3}",
                v.name,
                v.outside,
                v.n,
                v.loa_bpm,
                100.0 * (v.n - v.outside) as f64 / v.n as f64,
                v.n,
                v.outside,
                v.p_value,
                threshold
            ),
        );
        let power = breathing_power(v.n, threshold, POWER_AT_LOA_MULTIPLE);
        let note = if power < WEAK_POWER {
            format!(
                ": at n = {} this check does not test the {}'s accuracy; that rests on its limit's own validation ({})",
                v.n,
                v.name,
                if v.loa_bpm == HEAD_BREATHING_TOLERANCE_BPM { "HEAD_VALIDATED_LOA_BPM, docs/results/head_radar_vitals.md" } else { "VALIDATED_LOA_BPM, docs/results/radar_vitals.md" }
            )
        } else {
            String::new()
        };
        r.info(format!("{}: power {power:.2} against errors at {POWER_AT_LOA_MULTIPLE} x its limit{note}", v.name));
    }
    let total = err_stats(all.iter().copied());
    r.info(format!("pooled (information only): {}/{} within their radar's limit", total.good, total.n));
    let day_windows = err_stats(all.iter().copied().filter(|b| !from_episode(b)));
    r.info(describe("day windows, ceiling nodes", BREATHING_TOLERANCE_BPM, &day_windows));
    for (name, prefix, loa) in [("ceiling node", "ceiling-node", BREATHING_TOLERANCE_BPM), ("robot head radar", "robot", HEAD_BREATHING_TOLERANCE_BPM)] {
        let s = err_stats(all.iter().copied().filter(|b| from_episode(b) && b.source.starts_with(prefix)));
        r.info(describe(&format!("episode, {name}"), loa, &s));
    }
    for b in all
        .iter()
        .filter(|b| acceptance::outside_limit(b.rate_bpm, b.truth_bpm, loa_of(b)))
        .take(10)
    {
        r.info(format!(
            "  off: {} {} {} est {:.1} truth {:.1} SNR {:.1} dB quality {:.1}",
            clock(b.t as f64),
            b.resident_id,
            b.source,
            b.rate_bpm,
            b.truth_bpm,
            b.snr_db,
            b.quality
        ));
    }

    // 3. Resident 1's day has the episode's Fall alarm, at the episode's time
    // (read from this run of the episode, not hard-coded).
    let is_fall =
        |e: &&vigil_contract::CareEvent| e.kind == EventKind::Fall && e.severity == Severity::Alarm;
    let expected = ep
        .recording
        .events
        .iter()
        .find(is_fall)
        .map(|e| crate::episode::day_t(ep.start_s, e.t));
    let fall = expected.and_then(|want| {
        rec.residents
            .iter()
            .filter(|res| res.info.id == episode::RESIDENT_ID)
            .flat_map(|res| res.events.iter())
            .filter(is_fall)
            .map(|e| e.t as f64)
            .min_by(|a, b| (a - want).abs().total_cmp(&(b - want).abs()))
    });
    r.expect(
        matches!((fall, expected), (Some(t), Some(w)) if (t - w).abs() <= FALL_TOLERANCE_S),
        match (fall, expected) {
            (Some(t), Some(w)) => format!(
                "resident 1 Fall alarm at {} ({t:.1} s); the episode's at {} (episode t = {:.1} s) +/- {FALL_TOLERANCE_S} s",
                clock(t),
                clock(w),
                w - ep.start_s
            ),
            (None, Some(w)) => format!("resident 1's day has no Fall alarm; the episode has one at {}", clock(w)),
            (_, None) => "the episode has no Fall alarm".into(),
        },
    );

    // 4. File size, and the file reads back as the contract.
    r.expect(
        json_bytes < MAX_JSON_BYTES,
        format!(
            "JSON size {:.0} kB (< {} kB)",
            json_bytes as f64 / 1e3,
            MAX_JSON_BYTES / 1000
        ),
    );
    let back = serde_json::from_str::<vigil_contract::DayRecording>(json);
    r.expect(
        back.as_ref()
            .is_ok_and(|b| b.residents.len() == rec.residents.len()),
        match &back {
            Ok(_) => "JSON reads back as a DayRecording".to_string(),
            Err(e) => format!("JSON does not read back as a DayRecording: {e}"),
        },
    );

    // 5. The day and the episode agree frame by frame.
    let i = day
        .roster
        .iter()
        .position(|p| p.id() == episode::RESIDENT_ID);
    let mismatch = match i {
        Some(i) => episode::mismatch(ep, &day.timelines[i]),
        None => Some("no resident 1".into()),
    };
    r.expect(
        mismatch.is_none(),
        format!(
            "resident 1 {}-{} states equal the episode's {} frames{}",
            clock(ep.start_s),
            clock(ep.end_s()),
            ep.recording.frames.len(),
            mismatch.map(|m| format!(": {m}")).unwrap_or_default()
        ),
    );

    // 6. The robot's day tiles [0, 86400) too.
    let iv = rec.robot.iter().map(|a| (a.start_s as f64, a.end_s as f64));
    let robot_gap = coverage_error(iv, 0.0, DAY_S as f64);
    r.expect(
        robot_gap.is_none(),
        format!(
            "robot activity covers [0, 86400) s in {} spans{}",
            rec.robot.len(),
            robot_gap.map(|m| format!(": {m}")).unwrap_or_default()
        ),
    );

    // 7. No state-change noise in the file.
    let noise = rec
        .residents
        .iter()
        .flat_map(|res| res.events.iter())
        .filter(|e| e.kind == EventKind::StateChanged)
        .count();
    r.expect(
        noise == 0,
        format!("{noise} StateChanged events in the file (expected 0)"),
    );

    // 8. Visits: the alarm response and 2-3 family visits.
    let kind_count = |k: VisitKind| rec.visits.iter().filter(|v| v.kind == k).count();
    let response = rec
        .visits
        .iter()
        .find(|v| v.kind == VisitKind::AlarmResponse && v.resident_id == episode::RESIDENT_ID);
    r.expect(
        response.is_some(),
        match response {
            Some(v) => format!(
                "alarm response visit {}-{} by {}",
                clock(v.start_s as f64),
                clock(v.end_s as f64),
                v.who
            ),
            None => "no alarm response visit for resident 1".into(),
        },
    );
    let family = kind_count(VisitKind::Family);
    r.expect(
        (2..=3).contains(&family),
        format!("{family} family visits (expected 2-3)"),
    );
    r.info(format!(
        "visits: {} routine, {} medication, {} meal, {} hygiene, {} alarm response, {} family",
        kind_count(VisitKind::Routine),
        kind_count(VisitKind::Medication),
        kind_count(VisitKind::Meal),
        kind_count(VisitKind::Hygiene),
        kind_count(VisitKind::AlarmResponse),
        family
    ));

    // 9. The website's episode file is this episode (else the day, built
    // from this run, would disagree with what the site plays).
    let (ok, line) = episode_file_item(episode_file.map(|(path, json)| (path, compare_episode_file(ep, json))));
    r.expect(ok, line);

    // Not a pass/fail item: where the shared floor plan is tighter than the
    // world's clearances (the routes then use the clearance they needed).
    for t in day.floor_plan.tight_spots() {
        r.info(format!("floor plan: {t}"));
    }
    r
}

/// One line per resident: sleep, mobility, alerts.
pub fn resident_table(day: &Day) -> Vec<String> {
    let mut v = vec![
        "resident     risk   aid  | in bed  asleep  eff  wake exits  bpm  | walk min    m  s2s  aid% | alerts alarms samples"
            .to_string(),
    ];
    for res in &day.recording.residents {
        let s = &res.sleep;
        let m = &res.mobility;
        let n = |sev: Severity| res.events.iter().filter(|e| e.severity == sev).count();
        v.push(format!(
            "{:<12} {:<6} {:<4} | {:5.1}h {:5.1}h {:4.0}% {:4} {:5} {:5.1} | {:8.1} {:5.0} {:4} {:4.0}% | {:6} {:6} {:7}",
            res.info.id,
            res.info.fall_risk,
            if res.info.uses_walking_aid { "yes" } else { "no" },
            s.time_in_bed_s / 3600.0,
            s.time_asleep_s / 3600.0,
            100.0 * s.efficiency,
            s.wake_ups,
            s.bed_exits,
            s.mean_breathing_bpm,
            m.walking_s / 60.0,
            m.walking_distance_m,
            m.sit_to_stand_count,
            100.0 * m.uses_aid_fraction,
            n(Severity::Alert),
            n(Severity::Alarm),
            res.breathing.len()
        ));
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::{Rng, SeedableRng};
    use rand_chacha::ChaCha8Rng;

    /// HEAD's sample sizes when the rule was written (docs/results/day_breathing_check/day-check-rule.txt).
    const CEILING_N: usize = 252;
    const ROBOT_N: usize = 7;
    const RUNS: u64 = 1000;

    fn sample(source: &str, err: f64) -> BreathingSample {
        BreathingSample { t: 0.0, resident_id: "r".into(), source: source.into(), rate_bpm: 15.0 + err as f32, truth_bpm: 15.0, quality: 10.0, distance_m: 1.7, snr_db: 15.0 }
    }

    /// One seeded run of a synthetic pipeline: each source's errors normal with
    /// `m` times the spread its limit implies (sigma = m x limit / 1.959964).
    fn passes(seed: u64, m_ceiling: f64, m_robot: f64) -> bool {
        let mut rng = ChaCha8Rng::seed_from_u64(seed);
        let mut normal = || {
            let (u1, u2): (f64, f64) = (rng.gen_range(f64::MIN_POSITIVE..1.0), rng.gen_range(0.0..1.0));
            (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()
        };
        let mut s: Vec<BreathingSample> = (0..CEILING_N).map(|_| sample("ceiling-node-3", normal() * m_ceiling * BREATHING_TOLERANCE_BPM as f64 / Z_95)).collect();
        s.extend((0..ROBOT_N).map(|_| sample("robot-1", normal() * m_robot * HEAD_BREATHING_TOLERANCE_BPM as f64 / Z_95)));
        let (v, threshold, unknown) = breathing_verdicts(s.iter());
        unknown == 0 && v.iter().all(|v| v.p_value >= threshold)
    }

    fn pass_rate(m_ceiling: f64, m_robot: f64) -> f64 {
        (0..RUNS).filter(|&seed| passes(seed, m_ceiling, m_robot)).count() as f64 / RUNS as f64
    }

    /// The rule's gate: a pipeline exactly at its validated limits passes in
    /// at least 95 % of 1,000 runs, and one at 1.5 x them fails in at least 95 %.
    #[test]
    fn a_pipeline_at_its_validated_limits_passes_and_one_at_1_5_times_them_fails() {
        let (at, off) = (pass_rate(1.0, 1.0), pass_rate(1.5, 1.5));
        eprintln!("both sources at their limits: pass {at:.3}; both at 1.5 x: fail {:.3}", 1.0 - off);
        assert!(at >= 0.95, "at the limits: pass {at}");
        assert!(1.0 - off >= 0.95, "at 1.5 x the limits: fail {}", 1.0 - off);
    }

    /// Amendment 1 (reported, not gating): each source degraded alone, the
    /// other at its limit, at 1.5 x and 2 x. The power the check prints
    /// (breathing_power) agrees with the runs within their noise, allowing
    /// for the other source's own false failures (at most alpha / k).
    #[test]
    fn each_source_s_power_alone_is_reported_and_matches_the_check_s_figure() {
        for m in [1.5, 2.0] {
            for (name, n, mc) in [("ceiling nodes", CEILING_N, 1.0 - pass_rate(m, 1.0)), ("robot head radar", ROBOT_N, 1.0 - pass_rate(1.0, m))] {
                let a = breathing_power(n, BREATHING_ALPHA / 2.0, m);
                eprintln!("power at {m} x the limit, the other source at its limit: {name} (n {n}): {mc:.3} over {RUNS} runs, {a:.3} computed");
                let tol = 3.0 * (a * (1.0 - a) / RUNS as f64).sqrt() + BREATHING_ALPHA / 2.0 + 0.005;
                assert!((mc - a).abs() <= tol, "{name} at {m} x: {mc} over the runs, {a} computed");
            }
        }
    }

    #[test]
    fn the_binomial_tail_and_the_normal_tail_are_exact_enough() {
        // P(Bin(7, 0.05) >= 2) = 1 - 0.95^7 - 7 x 0.05 x 0.95^6.
        let want = 1.0 - 0.95f64.powi(7) - 7.0 * 0.05 * 0.95f64.powi(6);
        assert!((binomial_upper_tail(7, 2, 0.05) - want).abs() < 1e-12);
        assert_eq!((binomial_upper_tail(7, 0, 0.05), binomial_upper_tail(7, 8, 0.05)), (1.0, 0.0));
        // The old bar at n = 259 (12 misses allowed) passed a pipeline at its limit with P = 0.466.
        assert!((1.0 - binomial_upper_tail(259, 13, 0.05) - 0.466).abs() < 0.001);
        // Two-sided 5 % at z = 1.959964.
        assert!((erfc(Z_95 / std::f64::consts::SQRT_2) - 0.05).abs() < 1e-6);
        assert!((erfc(-1.0) - (2.0 - erfc(1.0))).abs() < 1e-12);
    }

    #[test]
    fn each_radar_is_judged_by_its_own_limit_and_an_unknown_source_fails() {
        assert_eq!(breathing_source("ceiling-node-3"), Some(("ceiling nodes", BREATHING_TOLERANCE_BPM)));
        assert_eq!(breathing_source("robot-1"), Some(("robot head radar", HEAD_BREATHING_TOLERANCE_BPM)));
        assert_eq!(breathing_source("bed-sensor-1"), None);
        // A robot estimate 4.4 bpm off is within the head radar's 5.2, outside the ceiling's 4.1.
        let s = [sample("robot-1", -4.42), sample("ceiling-node-1", -4.42), sample("bed-sensor-1", 0.0)];
        let (v, threshold, unknown) = breathing_verdicts(s.iter());
        assert_eq!((v.len(), threshold, unknown), (2, BREATHING_ALPHA / 2.0, 1));
        let get = |name: &str| v.iter().find(|x| x.name == name).map(|x| (x.n, x.outside)).unwrap();
        assert_eq!((get("robot head radar"), get("ceiling nodes")), ((1, 0), (1, 1)));
    }

    /// The verdicts as 8a5301f0 computed them, by another route: each source's
    /// samples gathered first (in the order the sources first appear), then
    /// counted with 8a5301f0's comparison written out, the p-value by the tail
    /// (moved to vigil-radar with its body unchanged) at 0.05, and the alpha
    /// split by hand. Bits of every float.
    #[allow(clippy::type_complexity)]
    fn verdicts_by_hand(samples: &[BreathingSample]) -> (Vec<(&'static str, u32, usize, usize, u64)>, u64, usize) {
        let mut groups: Vec<(&'static str, f32, Vec<&BreathingSample>)> = Vec::new();
        let unknown = samples.iter().filter(|b| breathing_source(&b.source).is_none()).count();
        for b in samples {
            if let Some((name, loa)) = breathing_source(&b.source) {
                match groups.iter_mut().find(|g| g.0 == name) {
                    Some(g) => g.2.push(b),
                    None => groups.push((name, loa, vec![b])),
                }
            }
        }
        let rows = groups
            .iter()
            .map(|(name, loa, s)| {
                let k = s.iter().filter(|b| (b.rate_bpm - b.truth_bpm).abs() > *loa).count();
                (*name, loa.to_bits(), s.len(), k, binomial_upper_tail(s.len(), k, 0.05).to_bits())
            })
            .collect();
        (rows, (0.05 / groups.len().max(1) as f64).to_bits(), unknown)
    }

    /// The day's verdicts are the same, bit for bit, with the test in
    /// vigil-radar: seeded days of both sources at and beyond their limits,
    /// errors on the limits themselves and one f32 either side, a sample that
    /// is not a number, an unknown source, one source alone and none.
    #[test]
    fn the_verdicts_are_the_same_bit_for_bit_after_the_test_moved() {
        let mut days: Vec<Vec<BreathingSample>> = Vec::new();
        for seed in 0..40u64 {
            let mut rng = ChaCha8Rng::seed_from_u64(seed);
            let m = 0.8 + 0.05 * seed as f64;
            let mut s: Vec<BreathingSample> = (0..CEILING_N)
                .map(|_| sample("ceiling-node-3", rng.gen_range(-1.0..1.0) * 2.5 * m * BREATHING_TOLERANCE_BPM as f64))
                .collect();
            s.extend((0..ROBOT_N).map(|_| sample("robot-1", rng.gen_range(-1.0..1.0) * 2.5 * m * HEAD_BREATHING_TOLERANCE_BPM as f64)));
            days.push(s);
        }
        // Truth 0: each rate is its own error, so ±loa is exactly on the limit for any f32 loa (no f32 rate is exactly 4.1f32 from 15).
        let at = |source: &str, loa: f32| {
            vec![
                BreathingSample { rate_bpm: loa, truth_bpm: 0.0, ..sample(source, 0.0) },
                BreathingSample { rate_bpm: f32::from_bits(loa.to_bits() + 1), truth_bpm: 0.0, ..sample(source, 0.0) },
                BreathingSample { rate_bpm: f32::from_bits(loa.to_bits() - 1), truth_bpm: 0.0, ..sample(source, 0.0) },
                BreathingSample { rate_bpm: -loa, truth_bpm: 0.0, ..sample(source, 0.0) },
                BreathingSample { rate_bpm: f32::NAN, truth_bpm: 0.0, ..sample(source, 0.0) },
            ]
        };
        let mut edges = at("ceiling-node-1", BREATHING_TOLERANCE_BPM);
        edges.extend(at("robot-2", HEAD_BREATHING_TOLERANCE_BPM));
        edges.push(sample("bed-sensor-1", 9.0));
        days.push(edges);
        days.push(days[0].iter().filter(|b| b.source.starts_with("ceiling-node")).cloned().collect());
        days.push(Vec::new());
        for (d, day) in days.iter().enumerate() {
            let (verdicts, threshold, unknown) = breathing_verdicts(day.iter());
            let now: Vec<_> = verdicts.iter().map(|v| (v.name, v.loa_bpm.to_bits(), v.n, v.outside, v.p_value.to_bits())).collect();
            assert_eq!((now, threshold.to_bits(), unknown), verdicts_by_hand(day), "day {d}");
        }
        assert!(days[40][..5].iter().filter(|b| acceptance::outside_limit(b.rate_bpm, b.truth_bpm, BREATHING_TOLERANCE_BPM)).count() == 1, "only the f32 above the limit is outside");
    }

    /// Every radar with a validated limit has the day's source ids and the
    /// same limit here as in vigil-radar, so the two sources the selection
    /// splits its alpha over are the day's.
    #[test]
    fn every_radar_source_is_the_day_s_with_its_limit() {
        for (r, id) in RadarSource::ALL.iter().zip(["ceiling-node-2", "robot-1"]) {
            assert_eq!(radar_source(id), Some(*r));
            assert_eq!(breathing_source(id).map(|s| s.1), Some(r.validated_loa_bpm()), "{r:?}");
        }
        assert_eq!(radar_source("bed-sensor-1"), None);
    }

    /// The day is compared with the site's copy of resident 1's night, or not
    /// written: a missing copy fails like a different one (audit A-22).
    #[test]
    fn a_missing_episode_file_fails_the_check() {
        let (ok, line) = episode_file_item(None);
        assert!(!ok, "{line}");
        assert!(line.contains("not found"), "{line}");
        let (ok, line) = episode_file_item(Some(("recordings/x.json.gz", Err("40 events, the run has 41".into()))));
        assert!(!ok && line.contains("40 events, the run has 41"), "{line}");
        let (ok, line) = episode_file_item(Some(("recordings/x.json.gz", Ok("968 frames, 31 identical events".into()))));
        assert!(ok, "{line}");
        assert_eq!(line, "website episode recordings/x.json.gz matches this run: 968 frames, 31 identical events");
    }
}
