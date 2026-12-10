//! The C2 development set, C2-F (the C2 development plan, code/target-percd/out/c2-dev-plan.md, sha256
//! 8a055b05…, approved 2026-12-01 by the engineering review on the user's delegation): 192 visits of E-F's script
//! (Part E2's E2.13, E3's E-G and E4's E-I alike: a 20-minute stay, a carer arriving at the bathroom door about
//! 60 s before the long-stay alert) on fresh development seeds. It asks what Part E4's E-I failures classed
//! Other are, (a) a failure with no leave of InBathroom or (b) a leave no known mechanism explains, on
//! development visits only. It is development data, never a test set, and it decides nothing about Part E4.
//!
//! The set is rendered once (`vigil_perception_eval --c2-render`, from a clean clone of the commit that lands
//! this module) and pinned (`C2_PINS`) before any detection, fit or replay of it.

use crate::door_leaf;
use crate::e2;
use crate::episodes::{Episode, Transitions, VisitScript};
use crate::leaf_retrain;
use crate::stage::Lab;
use vigil_perception::state::StateConfig;
use vigil_perception::{CompanionRule, HoldAllowance, IdentityConfig, PerceptionConfig};

/// The set's name, as the development tools take it (`--n44-dev-detect C2-F`).
pub const C2_NAME: &str = "C2-F";
/// Visit k is seeded `C2_SEED_BASE + k` (the plan's P.1).
pub const C2_SEED_BASE: u64 = 30_000;
/// Seeds per resident and arrangement: twice E-F's.
pub const C2_SEEDS: u64 = 2 * e2::EF_SEEDS;
/// Seeds reserved for diagnosis only, never a test set (the plan's P.1).
pub const C2_DIAGNOSIS_SEEDS: std::ops::Range<u64> = 30_200..30_300;
/// Its cache directory under --data, never an earlier set's cache's name.
pub const C2_DIR: &str = "c2_dev_ef";

/// 8 residents × `C2_SEEDS` seeds × 2 arrangements: 192 visits.
pub fn len() -> usize {
    crate::sampler::RESIDENT_IDS as usize * C2_SEEDS as usize * 2
}

/// Its seeds, `C2_SEED_BASE` + k for k < `len()`.
pub fn seeds() -> std::ops::Range<u64> {
    C2_SEED_BASE..C2_SEED_BASE + len() as u64
}

/// Every visit's script: E-F's (`e2::EF_STAY_S` with `e2::EF_CARER`).
pub fn script() -> VisitScript {
    VisitScript { stay_s: e2::EF_STAY_S, companion: Some(e2::EF_CARER), transitions: Transitions::Snapped }
}

/// The 192 visits, visit k seeded `C2_SEED_BASE` + k, ids "c2f" + k, built as E-F's are
/// (`door_leaf::visits_seeded_n`, one script for all).
pub fn visits(lab: &Lab) -> Result<Vec<Episode>, String> {
    let id = |k: u64| (C2_SEED_BASE + k, format!("c2f{k:03}"));
    door_leaf::visits_seeded_n(lab, C2_SEEDS, id, |_| script())
}

/// C2-F's pin, (set, condition, frames, frames sha256, scripts sha256), the condition "as scripted": the
/// line its render printed (`--c2-render`, once, gated_run `c2r-f`, 2026-12-02 02:11:59Z to 2026-12-03
/// 17:48:01Z, from a clean clone of 656cc724, the commit that landed this module), and the files on disk
/// hashed again after it. The development tools check the cache against it (the scripts against this build,
/// the frame count and frames.u8's sha256) before any model runs on it.
pub const C2_PINS: &[(&str, &str, usize, &str, &str)] =
    &[(C2_NAME, "as scripted", 1_374_605, "1cc9d0253e0fcd390dbeea0108764845ea70da778a15a96e43cb59d0813c4f67", "ba60998dd2ca4c2e4bb16411c4db16052cf8a717a87fca0a2ba9b13dcb5cd339")];

pub fn pins() -> Vec<leaf_retrain::Pin> {
    C2_PINS.iter().map(|r| leaf_retrain::Pin { set: r.0.into(), condition: r.1.into(), frames: r.2, sha256: r.3.into(), scripts_sha256: r.4.into() }).collect()
}

/// The one pin of C2-F ("as scripted"): refused if there is none, or two.
pub fn pin() -> Result<leaf_retrain::Pin, String> {
    let pins = pins();
    let mut hit = pins.iter().filter(|p| p.set == C2_NAME && p.condition == "as scripted");
    match (hit.next(), hit.next()) {
        (Some(p), None) => Ok(p.clone()),
        (None, _) => Err(format!("{C2_NAME} is not pinned yet: no detection, fit or replay of it before its pins row")),
        _ => Err(format!("{C2_NAME} is pinned twice")),
    }
}

/// Every seed range C2-F must stay clear of, by name: Part E5's list (`e5::seed_ranges`: Part E4's list,
/// Part E4's sets, Part W's ranges from its code, REALVIDEO's simulated sets) and Part E5's four sets.
pub fn seed_ranges() -> Vec<(String, std::ops::Range<u64>)> {
    let mut named = crate::e5::seed_ranges();
    for s in crate::e5::E5Set::ALL {
        named.push((format!("Part E5 {}", s.name()), s.seed_base()..s.seed_base() + s.len() as u64));
    }
    named
}

/// The plan's candidates (P.5), each C1 plus one rule, by the rule's name in the development tools'
/// configuration names (`c1+a1` .. `c1+b4`). Its notes 2 and 3 read A1, B1 and B3 (sha256 04a9152f… and
/// e4649907…, both written before any detection of C2-F).
pub const RULES: [&str; 5] = ["a1", "b1", "b2", "b3", "b4"];
/// A1, the hold allowance: 0.3 m more for the gone rule, within 6.0 s of the last sighting (P.5; N2.3).
pub const A1_HOLD_ALLOWANCE: HoldAllowance = HoldAllowance { extra_m: 0.3, within_s: 6.0 };
/// B4, a wider place: `CompanionRule::place_m` 0.6 m instead of `COMPANION_RULE`'s 0.5 m (P.5).
pub const B4_PLACE_M: f32 = 0.6;

/// `base` with one of the plan's rules (`RULES`) on, at the plan's value; None for another name.
/// - `a1`: `IdentityConfig::hold_allowance` at `A1_HOLD_ALLOWANCE`;
/// - `b1`: `IdentityConfig::joint_frames` at the configuration's own `confirm_frames` (5);
/// - `b2`: `StateConfig::stay_ends_at_door`;
/// - `b3`: `IdentityConfig::stay_drops_identity`;
/// - `b4`: the companion rule's `place_m` at `B4_PLACE_M`, every other value as it was.
pub fn with_rule(base: PerceptionConfig, rule: &str) -> Option<PerceptionConfig> {
    let id = base.identity;
    let identity = |identity: IdentityConfig| PerceptionConfig { identity, ..base };
    Some(match rule {
        "a1" => identity(IdentityConfig { hold_allowance: A1_HOLD_ALLOWANCE, ..id }),
        "b1" => identity(IdentityConfig { joint_frames: base.state.confirm_frames, ..id }),
        "b2" => PerceptionConfig { state: StateConfig { stay_ends_at_door: true, ..base.state }, ..base },
        "b3" => identity(IdentityConfig { stay_drops_identity: true, ..id }),
        "b4" => identity(IdentityConfig { companion: CompanionRule { place_m: B4_PLACE_M, ..id.companion }, ..id }),
        _ => return None,
    })
}

/// Which of P.3's (b) sub-cases an Other (b) leave is, from the views at the leave.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubCase {
    /// No track holds the identity at the leave.
    B0,
    /// The holder's track is paired (`e2::paired_with`, `door_leaf::frame_pairs` within
    /// `metrics::SAME_PERSON_M`) with no true person on any frame from its first reported frame to the
    /// leave: a phantom.
    B1,
    /// The holder's track first held the identity before the true entry.
    B2,
    /// None of these.
    B3,
}

/// P.3's sub-case of an Other (b) leave at frame `leave`, the true entry being `entry`: the first of
/// b0, b1 and b2 that holds, in that order, else b3. The holder is the track taken for the resident on
/// the leave's frame; its first frame is the first it is reported on (the views hold the reported people).
pub fn sub_case(views: &[e2::View], entry: usize, leave: usize) -> SubCase {
    let Some(holder) = views.get(leave).and_then(|v| v.seen.iter().find(|q| q.1)).map(|q| q.0) else { return SubCase::B0 };
    let reported = |i: usize, held: bool| views[i].seen.iter().any(|q| q.0 == holder && (q.1 || !held));
    let first = (0..=leave).find(|&i| reported(i, false)).unwrap_or(leave);
    if (first..=leave).all(|i| e2::paired_with(&views[i], holder).is_none()) {
        return SubCase::B1;
    }
    if (0..=leave).find(|&i| reported(i, true)).is_some_and(|i| i < entry) {
        return SubCase::B2;
    }
    SubCase::B3
}

/// A failing visit's class under P.3, from `e2::classify_shipped`'s mechanism and cause.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// (a), by its start: N-44's entry conditions S1-S3 hold.
    EntryMissed,
    /// (a), by its start: anything else.
    OtherA,
    /// (b), by its end: the known companion mechanisms.
    Split,
    RePick,
    Switch,
    /// (b), by its end: anything else, with its sub-case at the leave (None: the stay was not left inside it).
    OtherB(Option<SubCase>),
}

impl Class {
    /// `classify_shipped`'s (mechanism, cause, frame) of one visit, Other (b) with its sub-case at the
    /// classed frame (`sub_case`).
    pub fn of(m: e2::Mechanism, cause: e2::Cause, at: Option<usize>, views: &[e2::View], entry: usize) -> Class {
        use e2::{Cause, Mechanism as M};
        match (cause, m) {
            (Cause::Start, M::EntryMissed) => Class::EntryMissed,
            (Cause::Start, _) => Class::OtherA,
            (Cause::End, M::Split) => Class::Split,
            (Cause::End, M::RePick) => Class::RePick,
            (Cause::End, M::Switch) => Class::Switch,
            (Cause::End, _) => Class::OtherB(at.map(|e| sub_case(views, entry, e))),
        }
    }

    /// The name the report gives it.
    pub fn name(&self) -> String {
        match self {
            Class::EntryMissed => "EntryMissed".into(),
            Class::OtherA => "Other (a)".into(),
            Class::Split => "Split".into(),
            Class::RePick => "RePick".into(),
            Class::Switch => "Switch".into(),
            Class::OtherB(Some(s)) => format!("Other (b) {}", format!("{s:?}").to_lowercase()),
            Class::OtherB(None) => "Other (b), no leave".into(),
        }
    }

    /// EntryMissed or Other, (a) or (b): what P.4's stopping rule counts.
    pub fn entry_missed_or_other(&self) -> bool {
        matches!(self, Class::EntryMissed | Class::OtherA | Class::OtherB(_))
    }
}

/// The failures a candidate targets (P.4's "0 failures of the kind it targets"), by P.5's headings: A1 is
/// "for (a), entry" (EntryMissed and Other (a)); B1, B2 and B3 "for (b), the leave" (Other (b)); B4 "for
/// the residual Split of ef01" (Split). None for a name that is not a candidate.
pub fn targets(rule: &str, c: Class) -> Option<bool> {
    Some(match rule {
        "a1" => matches!(c, Class::EntryMissed | Class::OtherA),
        "b1" | "b2" | "b3" => matches!(c, Class::OtherB(_)),
        "b4" => c == Class::Split,
        _ => return None,
    })
}

/// One candidate's counts that P.4 reads, against C1 on the same visits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Carry {
    /// Its failures of the kind it targets (`targets`), and C1's.
    pub targeted: usize,
    pub targeted_c1: usize,
    /// Its failing visits that do not fail under C1 (as (I1)).
    pub new_against_c1: usize,
    /// Its blocked returns (as (I3)).
    pub blocked: usize,
    /// Its returns later than `e4::LATE_RETURN_S`, and C1's (as (J4)).
    pub late: usize,
    pub late_c1: usize,
}

impl Carry {
    /// P.4: carried into a C2 registration only with 0 targeted failures, no failure C1 does not have, no
    /// blocked return, and no more returns later than 5 s than C1; and (the plan's note 4, N4.1) only
    /// where C1 has a failure of the kind it targets.
    pub fn carried(&self) -> bool {
        self.reasons().is_empty()
    }

    /// Why it is not carried: each condition it fails, in P.4's order after note 4's. Empty when carried.
    pub fn reasons(&self) -> Vec<String> {
        let mut why = Vec::new();
        if self.targeted_c1 == 0 {
            why.push("nothing to target on C2-F".to_string());
        }
        if self.targeted > 0 {
            why.push(format!("{} targeted failures", self.targeted));
        }
        if self.new_against_c1 > 0 {
            why.push(format!("{} failures C1 does not have", self.new_against_c1));
        }
        if self.blocked > 0 {
            why.push(format!("{} blocked returns", self.blocked));
        }
        if self.late > self.late_c1 {
            why.push(format!("{} returns later than {} s, C1 {}", self.late, crate::e4::LATE_RETURN_S, self.late_c1));
        }
        why
    }

    /// P.4's verdict as its table prints it: "yes", or "no: " and the reasons.
    pub fn verdict(&self) -> String {
        let why = self.reasons();
        if why.is_empty() {
            "yes".into()
        } else {
            format!("no: {}", why.join("; "))
        }
    }
}

/// P.4's stopping rule: with no EntryMissed or Other failure under the cell or C1, the result is the
/// upper bound and no candidate is chosen.
pub fn upper_bound_only(cell: &[Class], c1: &[Class]) -> bool {
    !cell.iter().chain(c1).any(|c| c.entry_missed_or_other())
}

/// LongBathroomStay alerts outside the true stay: raised before its entry or after its exit, the stay's
/// frames being `entry..=exit` as `e2::long_stay_outcome` counts them (exit: the first frame not
/// InBathroom).
pub fn alerts_outside(raised: &[usize], entry: usize, exit: usize) -> usize {
    raised.iter().filter(|&&i| i < entry || i > exit).count()
}

/// The returns as Part E4 reports them (E4.3): within the return window / within `e4::LATE_RETURN_S` /
/// later / blocked / not InBathroom at the true exit, and the largest.
pub fn returns_line(r: &[crate::e4::Return]) -> String {
    use crate::e4::{self, Return};
    let left: Vec<f32> = r.iter().filter_map(|x| if let Return::Left { after_s, .. } = x { Some(*after_s) } else { None }).collect();
    let window = door_leaf::return_window_s();
    let within = left.iter().filter(|&&s| s <= window).count();
    let by_late = left.iter().filter(|&&s| s > window && s <= e4::LATE_RETURN_S).count();
    let not_in = r.iter().filter(|x| **x == Return::NotInBathroom).count();
    let max = left.iter().copied().fold(0f32, f32::max);
    format!("{within} / {by_late} / {} / {} / {not_in}, max {max:.1} s", e4::late_returns(r), e4::blocked(r))
}

/// Whom a place claim's born figure is (P.3): on its first frame, `born`'s pairing among every track seen
/// on the frame (`seen`: track, position) with the true people (`e2::paired_with`): Some(true) the
/// resident, Some(false) another true person, None no true person.
pub fn claimed(truth: &[(String, bool, [f32; 2])], seen: &[(u32, Option<[f32; 2]>)], born: u32) -> Option<bool> {
    let v = e2::View { truth: truth.to_vec(), seen: seen.iter().map(|(k, p)| (*k, false, *p)).collect() };
    e2::paired_with(&v, born)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// C2-F is 192 visits of E-F's script on 30000 + k, and its seeds and its diagnosis reserve are clear of
    /// every range `seed_ranges` names (E5's list, REALVIDEO's and Part W's among them) and of each other.
    #[test]
    fn c2_f_has_its_size_script_and_disjoint_seeds() {
        assert_eq!(len(), 192);
        assert_eq!(len(), 2 * crate::e2::E2Set::F.len());
        assert_eq!(seeds(), 30_000..30_192);
        assert_eq!(script(), crate::e4::E4Set::I.script(0), "E-F's script, as E-I's");
        let earlier = seed_ranges();
        for name in ["E-F", "Part E3 E-G", "Part E4 E-I", "Part E5 E-M", "Part E5 E-P", "REALVIDEO R-NF", "REALVIDEO R-T", "Part W (wsets) diagnosis reserve"] {
            assert!(earlier.iter().any(|(n, _)| n == name), "{name} is among them");
        }
        let ours = [(C2_NAME.to_string(), seeds()), ("C2 diagnosis".to_string(), C2_DIAGNOSIS_SEEDS)];
        assert!(ours[0].1.end <= ours[1].1.start, "the set and its diagnosis reserve");
        for (a, ra) in &ours {
            for (b, rb) in &earlier {
                assert!(ra.end <= rb.start || rb.end <= ra.start, "{a} {ra:?} and {b} {rb:?} overlap");
            }
        }
    }

    /// C2-F is pinned once, "as scripted", at its render's line: 1,374,605 frames, two sha256 digests, the
    /// scripts digest the one its builder row's plan printed (ba60998d…). The development tools check the
    /// scripts against the running build.
    #[test]
    fn c2_f_is_pinned_once_at_its_renders_line() {
        let p = pin().expect("C2-F is pinned");
        assert_eq!((p.set.as_str(), p.condition.as_str(), p.frames), (C2_NAME, "as scripted", 1_374_605));
        assert!(door_leaf::is_sha256(&p.sha256) && door_leaf::is_sha256(&p.scripts_sha256));
        assert_eq!(p.scripts_sha256, "ba60998dd2ca4c2e4bb16411c4db16052cf8a717a87fca0a2ba9b13dcb5cd339");
        assert_eq!(C2_PINS.len(), 1, "nothing else is pinned");
    }

    /// Each candidate is C1 with its one rule on at the plan's value, and nothing else changed; A1's window
    /// covers the hold and the gone rule (5 s + 3 frames at 5 Hz = 5.6 s); C1 has every rule off.
    #[test]
    fn each_candidate_is_c1_with_one_rule_at_the_plans_value() {
        let h = vigil_perception::POPULATION_STATURE_M.unwrap();
        let c1 = vigil_perception::companion_fix(h);
        let on = |r: &str| with_rule(c1, r).unwrap();
        assert_eq!(on("a1"), PerceptionConfig { identity: IdentityConfig { hold_allowance: HoldAllowance { extra_m: 0.3, within_s: 6.0 }, ..c1.identity }, ..c1 });
        assert_eq!(on("b1"), PerceptionConfig { identity: IdentityConfig { joint_frames: 5, ..c1.identity }, ..c1 });
        assert_eq!(on("b2"), PerceptionConfig { state: StateConfig { stay_ends_at_door: true, ..c1.state }, ..c1 });
        assert!(c1.state.bathroom_return, "B2 needs the bathroom-return rule, on in C1");
        assert_eq!(on("b3"), PerceptionConfig { identity: IdentityConfig { stay_drops_identity: true, ..c1.identity }, ..c1 });
        let place = CompanionRule { place_m: 0.6, ..vigil_perception::COMPANION_RULE };
        assert_eq!(on("b4"), PerceptionConfig { identity: IdentityConfig { companion: place, ..c1.identity }, ..c1 });
        assert!(with_rule(c1, "a2").is_none() && with_rule(c1, "p").is_none());
        let i = c1.identity;
        assert!(!i.hold_allowance.on() && i.joint_frames == 0 && !i.stay_drops_identity && !c1.state.stay_ends_at_door);
        let to_gone_s = vigil_perception::IdentityConfig::default().hold_s + vigil_perception::state::GONE_FRAMES as f32 / crate::episodes::RATE_HZ;
        assert!((to_gone_s - 5.6).abs() < 1e-5 && to_gone_s <= A1_HOLD_ALLOWANCE.within_s, "{to_gone_s}");
        for r in RULES {
            assert_ne!(on(r), c1, "{r}");
        }
    }

    /// One frame of the views: the true people (id, resident?, position) and the reported tracks (track,
    /// taken for the resident?, position).
    fn view(truth: &[(&str, bool, [f32; 2])], seen: &[(u32, bool, Option<[f32; 2]>)]) -> e2::View {
        e2::View { truth: truth.iter().map(|(n, r, p)| (n.to_string(), *r, *p)).collect(), seen: seen.to_vec() }
    }

    /// P.3's sub-cases at a leave on frame 4 of five, the true entry on frame 2, the resident at (1, 1)
    /// and a carer at (3, 1): b0, nobody holds the identity; b1, its holder never lies within 1.0 m of a
    /// true person; b2, its holder (the carer's track) held it before the entry; b3, none of these (the
    /// carer's track took it during the stay). b0 is checked before b1, and b1 before b2.
    #[test]
    fn an_other_b_leave_gets_its_sub_case() {
        let truth = [("r", true, [1.0, 1.0]), ("c", false, [3.0, 1.0])];
        let frames = |seen: &dyn Fn(usize) -> Vec<(u32, bool, Option<[f32; 2]>)>| -> Vec<e2::View> { (0..5).map(|i| view(&truth, &seen(i))).collect() };
        let nobody = frames(&|_| vec![(7, false, Some([3.0, 1.0]))]);
        assert_eq!(sub_case(&nobody, 2, 4), SubCase::B0);
        let phantom = frames(&|i| if i >= 1 { vec![(9, i >= 3, Some([6.0, 4.0]))] } else { vec![] });
        assert_eq!(sub_case(&phantom, 2, 4), SubCase::B1);
        let before = frames(&|i| vec![(7, true, Some([3.0, 1.0]))].into_iter().filter(|_| i != 2).collect());
        assert_eq!(sub_case(&before, 2, 4), SubCase::B2, "held from frame 0, before the entry");
        let during = frames(&|i| vec![(7, i >= 3, Some([3.0, 1.0]))]);
        assert_eq!(sub_case(&during, 2, 4), SubCase::B3);
        let phantom_before = frames(&|_| vec![(9, true, Some([6.0, 4.0]))]);
        assert_eq!(sub_case(&phantom_before, 2, 4), SubCase::B1, "b1 before b2");
        // Classes from classify_shipped's mechanism and cause.
        use e2::{Cause, Mechanism as M};
        assert_eq!(Class::of(M::EntryMissed, Cause::Start, Some(3), &during, 2), Class::EntryMissed);
        assert_eq!(Class::of(M::Other, Cause::Start, None, &during, 2), Class::OtherA);
        assert_eq!(Class::of(M::Split, Cause::End, Some(4), &during, 2), Class::Split);
        assert_eq!(Class::of(M::Other, Cause::End, Some(4), &during, 2), Class::OtherB(Some(SubCase::B3)));
        assert_eq!(Class::of(M::Other, Cause::End, None, &during, 2), Class::OtherB(None));
        assert_eq!(Class::OtherB(Some(SubCase::B1)).name(), "Other (b) b1");
    }

    /// P.4: each candidate's target, the carry rule's four conditions, and the stopping rule.
    #[test]
    fn the_carry_and_stopping_rules_are_p4s() {
        let b = Class::OtherB(Some(SubCase::B2));
        assert_eq!(targets("a1", Class::EntryMissed), Some(true));
        assert_eq!(targets("a1", Class::OtherA), Some(true));
        assert_eq!(targets("a1", b), Some(false));
        for r in ["b1", "b2", "b3"] {
            assert_eq!((targets(r, b), targets(r, Class::OtherB(None)), targets(r, Class::Split), targets(r, Class::OtherA)), (Some(true), Some(true), Some(false), Some(false)), "{r}");
        }
        assert_eq!((targets("b4", Class::Split), targets("b4", b)), (Some(true), Some(false)));
        assert_eq!(targets("p", Class::Split), None, "A2 is reported only");
        let ok = Carry { targeted_c1: 1, late: 2, late_c1: 2, ..Carry::default() };
        assert!(ok.carried());
        assert_eq!(ok.verdict(), "yes");
        let late = format!("3 returns later than {} s, C1 2", crate::e4::LATE_RETURN_S);
        let cases = [
            (Carry { targeted_c1: 0, ..ok }, "nothing to target on C2-F"),
            (Carry { targeted: 1, ..ok }, "1 targeted failures"),
            (Carry { new_against_c1: 1, ..ok }, "1 failures C1 does not have"),
            (Carry { blocked: 1, ..ok }, "1 blocked returns"),
            (Carry { late: 3, ..ok }, late.as_str()),
        ];
        for (bad, why) in cases {
            assert!(!bad.carried(), "{bad:?}");
            assert_eq!(bad.verdict(), format!("no: {why}"));
        }
        let all = Carry { targeted: 1, targeted_c1: 0, new_against_c1: 2, blocked: 1, late: 3, late_c1: 2 };
        assert_eq!(all.reasons().len(), 5, "every reason, in order: {:?}", all.reasons());
        assert!(all.verdict().starts_with("no: nothing to target on C2-F; 1 targeted failures; "), "{}", all.verdict());
        assert!(upper_bound_only(&[Class::Split], &[Class::RePick, Class::Switch]));
        assert!(!upper_bound_only(&[Class::Split], &[Class::OtherA]));
        assert!(!upper_bound_only(&[b], &[]));
        assert!(!upper_bound_only(&[Class::EntryMissed], &[]));
    }

    /// Alerts outside the stay, the returns line, and whom a claimed birth is.
    #[test]
    fn the_reported_counts_read_as_p3_has_them() {
        assert_eq!(alerts_outside(&[1, 5, 9, 10, 11], 5, 10), 2, "the stay's frames 5..=10");
        use crate::e4::Return;
        let r = [Return::Left { after_s: 0.4, hers: true }, Return::Left { after_s: 3.0, hers: true }, Return::Left { after_s: 7.5, hers: false }, Return::Blocked, Return::NotInBathroom];
        assert_eq!(returns_line(&r), "1 / 1 / 1 / 1 / 1, max 7.5 s");
        let truth = [("r".to_string(), true, [1.0, 1.0]), ("c".to_string(), false, [3.0, 1.0])];
        assert_eq!(claimed(&truth, &[(4, Some([3.2, 1.0])), (5, Some([1.1, 1.0]))], 5), Some(true), "the resident");
        assert_eq!(claimed(&truth, &[(4, Some([3.2, 1.0]))], 4), Some(false), "the carer");
        assert_eq!(claimed(&truth, &[(4, Some([3.2, 1.0])), (6, Some([3.5, 1.0]))], 6), None, "the carer is paired with the nearer figure");
    }

    /// Its cache takes no earlier set's cache's name.
    #[test]
    fn no_c2_cache_has_an_earlier_caches_name() {
        let mut earlier: Vec<String> = leaf_retrain::CONDITIONS.iter().flat_map(|c| [c.dir_name(), c.smoke_dir_name(), e2::cache_dir_name(c, false), e2::cache_dir_name(c, true)]).collect();
        earlier.extend([e2::ef_dir_name(false).to_string(), e2::ef_dir_name(true).to_string()]);
        earlier.extend(crate::e3::E3Set::ALL.map(|s| s.dir_name().to_string()));
        earlier.extend(crate::e4::E4Set::ALL.map(|s| s.dir_name().to_string()));
        earlier.extend(crate::e5::E5Set::ALL.map(|s| s.dir_name().to_string()));
        earlier.push(crate::wsets::WSet::NF_DIR.to_string());
        assert!(!earlier.iter().any(|d| d == C2_DIR) && !C2_DIR.starts_with("part_"), "{C2_DIR}: Part W's caches are part_w_*, every Part's part_*");
    }
}
