//! The walker fit warm start's pre-registered evaluation
//! (docs/results/perception_walker_warmstart_preregistration.md, 581c42b0,
//! Amendment 1 6e96abd3): its two arms, the 30 s matching of AidOutOfReach
//! decisions, the heading difference of the warm-against-full comparison,
//! and the §4 thresholds. Scored by `vigil_perception_eval --walker-warmstart`
//! (the episodes) and `vigil_realdata --latency --warm-start` (the latency).

use vigil_perception::PerceptionConfig;

/// §3.2's window [D], s: a decision under one feed matches one under the other this close.
pub const AID_DECISION_WINDOW_S: f32 = 30.0;
/// §4: the warm arm's aid placement p95 may exceed HEAD's by this much, m
/// (one coarse grid step, `walker::COARSE_STEP_M`).
pub const PLACEMENT_P95_MARGIN_M: f32 = 0.05;
/// §3.3: the product's 5 Hz period, ms.
pub const PERIOD_MS: f32 = 200.0;
/// §4 [D]: at most this share of the warm build's walker frames over the period, %.
pub const OVER_PERIOD_MAX_PCT: f64 = 1.0;
/// §3.3 [D]: the latency is taken only while the 1-minute load average is below this.
pub const LOAD_BELOW: f64 = 40.0;

/// The two registered arms, from `p0()`: the validation episodes' choice with
/// the floor-exit rules, the defaults when they were registered. HEAD with the
/// full search every frame (`warm_start` off), and the warm start
/// (`warm_start` on). Both with the fit memo off (`fit_memo`): §3 defines
/// HEAD's arm as the full search every frame, and the warm arm differs from
/// it only by the warm start.
pub fn arms() -> [PerceptionConfig; 2] {
    let mut head = PerceptionConfig::p0();
    head.walker.fit_memo = false;
    head.walker.warm_start = false;
    let mut warm = head;
    warm.walker.warm_start = true;
    [head, warm]
}

/// A latency row beside the arms, not pre-registered, reported only, with no
/// threshold: the fit memo on with the warm start off. (With the warm start
/// on the perceiver does not consult the memo, `Perceiver::track_walker`, so
/// memo on with it on would repeat the warm arm.)
pub fn memo_arm() -> PerceptionConfig {
    let [mut head, _] = arms();
    head.walker.fit_memo = true;
    head
}

/// One feed's decisions matched one to one against another's.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Matching {
    pub matched: usize,
    /// The reference feed's decisions left unmatched (missed), s.
    pub missed: Vec<f32>,
    /// The other feed's decisions left unmatched (false), s.
    pub false_: Vec<f32>,
}

/// Match `seen` (decision times, s) against `truth` one to one within
/// `window_s` either way (inclusive): in time order, each of `truth` takes
/// the earliest unmatched one of `seen` in its window. For times on a line
/// this makes as many matches as any pairing can.
pub fn match_decisions(truth: &[f32], seen: &[f32], window_s: f32) -> Matching {
    let sorted = |v: &[f32]| {
        let mut v = v.to_vec();
        v.sort_by(f32::total_cmp);
        v
    };
    let (truth, seen) = (sorted(truth), sorted(seen));
    let mut used = vec![false; seen.len()];
    let mut m = Matching::default();
    for t in truth {
        match (0..seen.len()).find(|&j| !used[j] && (seen[j] - t).abs() <= window_s) {
            Some(j) => {
                used[j] = true;
                m.matched += 1;
            }
            None => m.missed.push(t),
        }
    }
    m.false_ = seen.iter().zip(&used).filter(|(_, u)| !**u).map(|(s, _)| *s).collect();
    m
}

/// Two walker headings' difference over a half turn, degrees in [0, 90]: the
/// fit's coarse search spans a half turn, the walker's frame turned about
/// differs only in the cross bar and the grips, and the heading is not
/// reported (`walker::fit`).
pub fn heading_difference_deg(a_rad: f32, b_rad: f32) -> f32 {
    let d = (a_rad - b_rad).to_degrees().rem_euclid(180.0);
    d.min(180.0 - d)
}

/// The same over a full turn, degrees in [0, 180].
pub fn heading_difference_full_turn_deg(a_rad: f32, b_rad: f32) -> f32 {
    let d = (a_rad - b_rad).to_degrees().rem_euclid(360.0);
    d.min(360.0 - d)
}

/// An arm's thresholded figures on a set of episodes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArmFigures {
    pub missed: usize,
    pub false_: usize,
    pub placement_p95_m: f32,
}

/// §4's episode thresholds, the warm arm against HEAD on the same episodes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Verdict {
    /// No added missed AidOutOfReach decision.
    pub missed: bool,
    /// No added false AidOutOfReach decision.
    pub false_: bool,
    /// Placement p95 at most HEAD's plus `PLACEMENT_P95_MARGIN_M`.
    pub placement: bool,
}

impl Verdict {
    pub fn passes(&self) -> bool {
        self.missed && self.false_ && self.placement
    }
}

/// The p95s compare to within this, m: below the f32 rounding of a sum of
/// metres, far below any placement that matters.
const P95_ROUNDING_M: f32 = 1e-6;

pub fn verdict(head: &ArmFigures, warm: &ArmFigures) -> Verdict {
    Verdict {
        missed: warm.missed <= head.missed,
        false_: warm.false_ <= head.false_,
        placement: warm.placement_p95_m <= head.placement_p95_m + PLACEMENT_P95_MARGIN_M + P95_ROUNDING_M,
    }
}

/// §4's latency threshold for the warm build: `over` of its `walker_frames`
/// past the period, at most `OVER_PERIOD_MAX_PCT` %. None, deciding nothing,
/// without a walker frame, or when the 1-minute load average reached
/// `LOAD_BELOW` during the run (`max_load`): the figure is not taken then.
pub fn latency_verdict(over: usize, walker_frames: usize, max_load: f64) -> Option<bool> {
    (walker_frames > 0 && max_load < LOAD_BELOW).then(|| 100.0 * over as f64 / walker_frames as f64 <= OVER_PERIOD_MAX_PCT)
}

/// The 1-minute load average of /proc/loadavg's text.
pub fn load_1min(loadavg: &str) -> Option<f64> {
    loadavg.split_whitespace().next()?.parse().ok()
}

/// A process's nice value from its /proc/<pid>/stat line (field 19, counted
/// after the parenthesised command name, which may hold spaces).
pub fn nice_of(stat: &str) -> Option<i32> {
    stat.rsplit_once(')')?.1.split_whitespace().nth(16)?.parse().ok()
}

/// A /proc/<pid>/status `Cpus_allowed_list` of exactly one CPU.
pub fn one_cpu(cpus_allowed_list: &str) -> bool {
    let s = cpus_allowed_list.trim();
    !s.is_empty() && s.chars().all(|c| c.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The two arms differ only in the warm start, both with the fit memo
    /// off, and HEAD's arm is `p0()` (the validation episodes' choice with
    /// the floor-exit rules) with the memo off.
    #[test]
    fn the_two_arms_differ_only_in_the_warm_start() {
        let [head, warm] = arms();
        assert!(!head.walker.fit_memo && !warm.walker.fit_memo, "the fit memo off in both");
        assert!(!head.walker.warm_start && warm.walker.warm_start);
        let mut w = warm;
        w.walker.warm_start = false;
        assert_eq!(w, head, "nothing else differs");
        let mut d = PerceptionConfig::p0();
        d.walker.fit_memo = false;
        assert_eq!(head, d, "HEAD's arm is p0() with the memo off");
        let memo = memo_arm();
        assert!(memo.walker.fit_memo && !memo.walker.warm_start);
    }

    /// Synthetic alert streams through the 30 s matching: inside the window
    /// (30 s itself included) a decision matches, beyond it the one is missed
    /// and the other false; one decision matches at most one; the order of
    /// the inputs does not matter; the earliest in the window is taken, which
    /// leaves a later truth its own match.
    #[test]
    fn decisions_match_one_to_one_within_30_s() {
        let w = AID_DECISION_WINDOW_S;
        assert_eq!(match_decisions(&[], &[], w), Matching::default());
        assert_eq!(match_decisions(&[100.0], &[129.0], w), Matching { matched: 1, missed: vec![], false_: vec![] });
        assert_eq!(match_decisions(&[100.0], &[70.0], w).matched, 1, "30 s early is inside");
        assert_eq!(match_decisions(&[100.0], &[130.0], w).matched, 1, "30 s late is inside");
        assert_eq!(match_decisions(&[100.0], &[131.0], w), Matching { matched: 0, missed: vec![100.0], false_: vec![131.0] });
        assert_eq!(match_decisions(&[100.0], &[], w), Matching { matched: 0, missed: vec![100.0], false_: vec![] });
        assert_eq!(match_decisions(&[], &[5.0, 50.0], w), Matching { matched: 0, missed: vec![], false_: vec![5.0, 50.0] });
        // One seen decision cannot answer two true ones.
        assert_eq!(match_decisions(&[100.0, 110.0], &[105.0], w), Matching { matched: 1, missed: vec![110.0], false_: vec![] });
        // Two seen in one window: one matches, the other is false.
        assert_eq!(match_decisions(&[100.0], &[95.0, 120.0], w), Matching { matched: 1, missed: vec![], false_: vec![120.0] });
        // Earliest first: 110 takes 85, which leaves 112 to 140 (nearest
        // first, 110 would take 112 and leave 140 none). Inputs unordered.
        assert_eq!(match_decisions(&[140.0, 110.0], &[112.0, 85.0], w), Matching { matched: 2, missed: vec![], false_: vec![] });
    }

    #[test]
    fn heading_differences_fold_the_turn() {
        let r = |d: f32| d.to_radians();
        let close = |a: f32, b: f32| (a - b).abs() < 1e-3;
        assert!(close(heading_difference_deg(r(10.0), r(350.0)), 20.0));
        assert!(close(heading_difference_deg(r(0.0), r(179.0)), 1.0), "a half turn apart is the same frame");
        assert!(close(heading_difference_deg(r(30.0), r(120.0)), 90.0));
        assert!(close(heading_difference_full_turn_deg(r(0.0), r(179.0)), 179.0));
        assert!(close(heading_difference_full_turn_deg(r(10.0), r(350.0)), 20.0));
        assert!(close(heading_difference_full_turn_deg(r(-170.0), r(170.0)), 20.0));
    }

    #[test]
    fn the_thresholds_are_section_4s() {
        let head = ArmFigures { missed: 2, false_: 1, placement_p95_m: 0.30 };
        assert!(verdict(&head, &head).passes(), "equal to HEAD passes");
        let at_margin = ArmFigures { placement_p95_m: 0.35, ..head };
        assert!(verdict(&head, &at_margin).placement);
        assert!(!verdict(&head, &ArmFigures { placement_p95_m: 0.3501, ..head }).placement);
        let v = verdict(&head, &ArmFigures { missed: 3, false_: 0, placement_p95_m: 0.10 });
        assert_eq!(v, Verdict { missed: false, false_: true, placement: true });
        assert!(!v.passes());
        assert!(!verdict(&head, &ArmFigures { false_: 2, ..head }).false_, "an added false decision fails");
        assert_eq!(latency_verdict(1, 100, 39.9), Some(true), "1 % passes");
        assert_eq!(latency_verdict(2, 199, 12.0), Some(false), "1.005 % fails");
        assert_eq!(latency_verdict(0, 100, 40.0), None, "load 40 or more decides nothing");
        assert_eq!(latency_verdict(0, 0, 1.0), None, "no walker frame decides nothing");
    }

    #[test]
    fn the_run_conditions_are_read_from_proc() {
        assert_eq!(load_1min("37.52 30.10 28.00 3/1200 4242\n"), Some(37.52));
        assert_eq!(load_1min(""), None);
        let stat = "4242 (vigil real data) R 1 4242 4242 0 -1 4194304 100 0 0 0 5 1 0 0 39 19 1 0 12345 0 0";
        assert_eq!(nice_of(stat), Some(19));
        assert_eq!(nice_of("4242 (x) S 1 1 1 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 1 0 0"), Some(0));
        assert!(one_cpu("7\n") && one_cpu("12"));
        assert!(!one_cpu("0-3") && !one_cpu("1,5") && !one_cpu(""));
    }
}
