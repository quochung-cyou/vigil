//! Part E4 (docs/results/perception_part_e4_preregistration.md): the companion
//! rule on the cell under M1 (`vigil_perception::companion_fix`), tested once
//! on four fresh sets built as earlier parts' sets on new seeds:
//! - E-I as E-G (E-F's script: a long stay, a carer arriving 60 s before the
//!   long-stay alert);
//! - E-J as E-H (E2-C's: a carer at the bathroom door during a short stay);
//! - E-K as E2-D (a carer or a visitor in the room, 1.5-3 m from the door);
//! - E-L as E2-B, as scripted (bathroom visits with no one else in the room).
//!
//! Each set's bars compare C1 with the cell on the same visits (`no_new`,
//! `at_most`), with the returns judged by `return_of`. Nothing here is scored
//! until the sets are rendered and pinned (`vigil_perception_eval
//! --part-e4-render`, `--part-e4-score`).

use crate::door_leaf;
use crate::e2;
use crate::episodes::{Episode, Transitions, VisitScript, VISIT_STAY_S};
use crate::leaf_retrain::{self, EC_CARER, EC_STAY_S};
use crate::stage::Lab;
use vigil_core::state::PersonState;

/// Part E4's four sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum E4Set {
    I,
    J,
    K,
    L,
}

/// What a set's bars read of each visit (E4.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Measure {
    /// E-I: the long stay's alert against its deadline (`e2::long_stay_outcome`).
    LongStay,
    /// E-J and E-K: F3's leaves of InBathroom (`leaf_retrain::leaves`).
    Leaves,
    /// E-L: the door-leaf visit, entry, held and return (`door_leaf::visit_of`).
    Visit,
}

impl E4Set {
    pub const ALL: [E4Set; 4] = [E4Set::I, E4Set::J, E4Set::K, E4Set::L];

    pub fn name(self) -> &'static str {
        match self {
            E4Set::I => "E-I",
            E4Set::J => "E-J",
            E4Set::K => "E-K",
            E4Set::L => "E-L",
        }
    }

    pub fn tag(self) -> &'static str {
        match self {
            E4Set::I => "ei",
            E4Set::J => "ej",
            E4Set::K => "ek",
            E4Set::L => "el",
        }
    }

    /// Visit k is seeded `seed_base() + k`.
    pub fn seed_base(self) -> u64 {
        match self {
            E4Set::I => 16_800,
            E4Set::J => 16_900,
            E4Set::K => 17_700,
            E4Set::L => 17_800,
        }
    }

    /// Seeds per resident and arrangement: E-F's for E-I, Part B's for the rest.
    fn seeds(self) -> u64 {
        match self {
            E4Set::I => e2::EF_SEEDS,
            _ => door_leaf::VISIT_SEEDS,
        }
    }

    /// 8 residents × seeds × 2 arrangements.
    pub fn len(self) -> usize {
        crate::sampler::RESIDENT_IDS as usize * self.seeds() as usize * 2
    }

    /// Visit k's script: E-F's for E-I, E2-C's for E-J, E2-D's for E-K (its
    /// companion by k, `leaf_retrain::ed_companion`), Part B's for E-L.
    pub fn script(self, k: u64) -> VisitScript {
        match self {
            E4Set::I => VisitScript { stay_s: e2::EF_STAY_S, companion: Some(e2::EF_CARER), transitions: Transitions::Snapped },
            E4Set::J => VisitScript { stay_s: EC_STAY_S, companion: Some(EC_CARER), transitions: Transitions::Snapped },
            E4Set::K => VisitScript { stay_s: VISIT_STAY_S, companion: Some(leaf_retrain::ed_companion(k)), transitions: Transitions::Snapped },
            E4Set::L => VisitScript::PART_B,
        }
    }

    pub fn measure(self) -> Measure {
        match self {
            E4Set::I => Measure::LongStay,
            E4Set::J | E4Set::K => Measure::Leaves,
            E4Set::L => Measure::Visit,
        }
    }

    /// Its cache directory under --data, never an earlier part's cache's name.
    pub fn dir_name(self) -> &'static str {
        match self {
            E4Set::I => "part_e4_ei",
            E4Set::J => "part_e4_ej",
            E4Set::K => "part_e4_ek",
            E4Set::L => "part_e4_el",
        }
    }
}

/// The visits of `set`, visit k seeded `set.seed_base()` + k, ids its tag +
/// k, built as Part E2 builds its sets (`door_leaf::visits_seeded_n`); E-L's
/// bathroom door as scripted (`door_leaf::with_door`, `Door::Scripted`).
pub fn visits(lab: &Lab, set: E4Set) -> Result<Vec<Episode>, String> {
    let (base, tag) = (set.seed_base(), set.tag());
    let id = |k: u64| (base + k, format!("{tag}{k:02}"));
    door_leaf::visits_seeded_n(lab, set.seeds(), id, |k| set.script(k))
}

/// Part E4's pins: each set's frames and the sha256 of its frames.u8 and
/// scripts.tsv, as (set, condition, frames, frames sha256, scripts sha256),
/// the condition "as scripted". Each line is its landing check's
/// (`--part-e4-check`, E4.6 step 4, at 70dce620, the commit that landed E4's
/// tool row), and the line its render printed (`--part-e4-render`, once per
/// set, from tree 96ea95b2 + patch sha256 51096707, E4.6 step 2). They are
/// landed by the sets' pins row (E4.6 step 5) before any model ran on any
/// set. The scorer refuses a set without its pin, and a cache unlike it.
pub const E4_PINS: &[(&str, &str, usize, &str, &str)] = &[
    ("E-I", "as scripted", 687232, "48cd5f585afe3ca38d69a2ffb186ff888c0a0c738872e9eda35db5f24260f30a", "b13842bb8c4b265e57d0485079966aad00476a2207ff0f5a9f4d779ce164e66f"),
    ("E-J", "as scripted", 70072, "b3476901983c0b4d0a87e36fbe695328e9a3bc3e9b8c56de0f9d2cb5e195dfc7", "f156acdbc078527729ca4c152923e0985e2b4a6080b79538c1340e99ace39350"),
    ("E-K", "as scripted", 41284, "3ece1550d8bf8cd0be3231af830ed112665824f78855de13c8a9f9e524c2c47b", "335cee84193f1e18a9366d23a8b19826b46556998848bf1806e3c1f4d57288c0"),
    ("E-L", "as scripted", 41337, "d9f47f7793573a59486257d5ee46dcc059a2384bad93ee95e2f7a93bd9492f88", "6a0e4d9f711ec4ae36d08cad070e44d664f03f178980fd4ce78b4f3caf35c89c"),
];

pub fn pins() -> Vec<leaf_retrain::Pin> {
    E4_PINS.iter().map(|r| leaf_retrain::Pin { set: r.0.into(), condition: r.1.into(), frames: r.2, sha256: r.3.into(), scripts_sha256: r.4.into() }).collect()
}

/// The one pin of `set` ("as scripted"): refused if there is none, or two.
pub fn pin_for(pins: &[leaf_retrain::Pin], set: E4Set) -> Result<&leaf_retrain::Pin, String> {
    let mut hit = pins.iter().filter(|p| p.set == set.name() && p.condition == "as scripted");
    match (hit.next(), hit.next()) {
        (Some(p), None) => Ok(p),
        (None, _) => Err(format!("Part E4 pins nothing for {}: no pin, no scoring", set.name())),
        _ => Err(format!("Part E4 pins {} twice", set.name())),
    }
}

/// Every seed range Part E4's sets must stay clear of, by name: Part E2's
/// test's ranges (`e2::seed_ranges`), Part E3's sets, N-44 cycle 2's
/// development sets, row T's, and Part W's (its registration r2-a1, the
/// diagnosis seeds 24900 and 24901 spent, 26000-26099 for further
/// diagnosis).
pub fn seed_ranges() -> Vec<(String, std::ops::Range<u64>)> {
    let mut named = e2::seed_ranges();
    for s in crate::e3::E3Set::ALL {
        named.push((format!("Part E3 {}", s.name()), s.seed_base()..s.seed_base() + s.len() as u64));
    }
    named.push(("N-44 cycle 2's development sets".into(), 18_000..19_000));
    named.push(("the datasets' 11000-11002".into(), 11_000..11_003));
    named.push(("row T".into(), 20_000..20_070));
    for (name, r) in [
        ("Part W: M2's data splits", 23_000..23_003),
        ("Part W: W-A", 24_100..24_101),
        ("Part W: W-B", 24_200..24_201),
        ("Part W: W-C", 24_300..24_301),
        ("Part W: W-NA", 24_400..24_472),
        ("Part W: W-NB", 24_500..24_548),
        ("Part W: W-NC", 24_600..24_648),
        ("Part W: W-ND", 24_700..24_748),
        ("Part W: W-NE", 24_800..24_803),
        ("Part W: W-NF", 25_000..25_096),
        ("Part W: spent diagnosis seeds", 24_900..24_902),
        ("Part W: further diagnosis", 26_000..26_100),
    ] {
        named.push((name.into(), r));
    }
    named
}

/// The return of one visit (E4.3 (I3), (J3), (J4)): the care engine's first
/// leave of InBathroom at or after the true exit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Return {
    /// Left this long after the true exit, s; and whether the person taken
    /// for the resident on that frame is within `SAME_PERSON_M` of her.
    Left { after_s: f32, hers: bool },
    /// InBathroom at the true exit and not left by the visit's end.
    Blocked,
    /// Not InBathroom at the true exit (it was left before, or never entered).
    NotInBathroom,
}

/// `Return` of one visit: per frame its time, the resident's true state, the
/// care engine's confirmed state, and the distance from the person taken for
/// the resident to her (`door_leaf::resident_gaps`).
pub fn return_of(t: &[f32], truth: &[Option<PersonState>], confirmed: &[Option<PersonState>], gap: &[Option<f32>]) -> Result<Return, String> {
    let inside = |s: &Option<PersonState>| *s == Some(PersonState::InBathroom);
    if truth.len() != t.len() || confirmed.len() != t.len() || gap.len() != t.len() {
        return Err("frames, truth, states and gaps differ in length".into());
    }
    let entry = truth.iter().position(inside).ok_or("the visit's truth is never InBathroom")?;
    let exit = (entry..truth.len()).find(|&i| !inside(&truth[i])).ok_or("the visit's truth never leaves InBathroom")?;
    if exit == 0 || !inside(&confirmed[exit - 1]) {
        return Ok(Return::NotInBathroom);
    }
    Ok(match (exit.max(1)..confirmed.len()).find(|&i| inside(&confirmed[i - 1]) && !inside(&confirmed[i])) {
        Some(k) => Return::Left { after_s: t[k] - t[exit], hers: gap[k].is_some_and(|g| g <= crate::metrics::SAME_PERSON_M) },
        None => Return::Blocked,
    })
}

/// A return later than this after the true exit counts for (J4) and (K3), s.
pub const LATE_RETURN_S: f32 = 5.0;

/// (I1): the visits, by index, that fail under C1 and not under the cell.
pub fn no_new(c1_fails: &[bool], cell_fails: &[bool]) -> Vec<usize> {
    c1_fails.iter().zip(cell_fails).enumerate().filter(|(_, (c, r))| **c && !**r).map(|(k, _)| k).collect()
}

/// (J1), (J2), (J4), (K1), (K3): C1's count at most the cell's.
pub fn at_most(c1: usize, cell: usize) -> bool {
    c1 <= cell
}

/// (J4), (K3): the returns later than `LATE_RETURN_S`.
pub fn late_returns(r: &[Return]) -> usize {
    r.iter().filter(|x| matches!(x, Return::Left { after_s, .. } if *after_s > LATE_RETURN_S)).count()
}

/// (I3), (J3), (K2): the blocked returns.
pub fn blocked(r: &[Return]) -> usize {
    r.iter().filter(|x| **x == Return::Blocked).count()
}

/// (L1): E-B's measures each on at least this many of E-L's 48 visits
/// (Part E's E.4 (b), `leaf_retrain::N44_AT_LEAST`).
pub const L1_AT_LEAST: usize = leaf_retrain::N44_AT_LEAST;

#[cfg(test)]
mod tests {
    use super::*;

    /// E-I is built as E-G (E-F), E-J as E-H (E2-C), E-K as E2-D and E-L as
    /// E2-B, each on its own seeds; every range is clear of every range named
    /// in `seed_ranges` (Part E2's test's, Part E3's, N-44 cycle 2's, row T's
    /// and Part W's) and of each other.
    #[test]
    fn the_sets_have_their_sizes_scripts_and_disjoint_seed_ranges() {
        assert_eq!(E4Set::ALL.map(|s| s.len()), [96, 48, 48, 48]);
        assert_eq!(E4Set::I.len(), crate::e3::E3Set::G.len());
        assert_eq!(E4Set::J.len(), crate::e3::E3Set::H.len());
        assert_eq!((E4Set::K.len(), E4Set::L.len()), (e2::E2Set::D.len(), e2::E2Set::B.len()));
        assert_eq!(E4Set::I.script(7), crate::e3::E3Set::G.script());
        assert_eq!(E4Set::J.script(7), crate::e3::E3Set::H.script());
        for k in 0..48 {
            assert_eq!(E4Set::K.script(k), VisitScript { stay_s: VISIT_STAY_S, companion: Some(leaf_retrain::ed_companion(k)), transitions: Transitions::Snapped });
            assert_eq!(E4Set::L.script(k), VisitScript::PART_B);
        }
        assert_eq!(E4Set::ALL.map(|s| s.measure()), [Measure::LongStay, Measure::Leaves, Measure::Leaves, Measure::Visit]);
        let earlier = seed_ranges();
        for name in ["E-F", "Part E3 E-G", "Part E3 E-H", "row T", "Part W: W-NF", "Part W: spent diagnosis seeds", "Part W: further diagnosis", "N-44 cycle 2's development sets"] {
            assert!(earlier.iter().any(|(n, _)| n == name), "{name} is among them");
        }
        let range = |s: E4Set| s.seed_base()..s.seed_base() + s.len() as u64;
        for a in E4Set::ALL {
            let ra = range(a);
            for (bn, rb) in earlier.iter().cloned().chain(E4Set::ALL.iter().filter(|b| **b != a).map(|b| (b.name().to_string(), range(*b)))) {
                assert!(ra.end <= rb.start || rb.end <= ra.start, "{} {ra:?} and {bn} {rb:?} overlap", a.name());
            }
        }
    }

    /// No E4 cache takes an earlier part's cache's name, nor another E4 set's.
    #[test]
    fn no_e4_cache_has_an_earlier_caches_name() {
        let mut earlier: std::collections::HashSet<String> = leaf_retrain::CONDITIONS.iter().flat_map(|c| [c.dir_name(), c.smoke_dir_name(), e2::cache_dir_name(c, false), e2::cache_dir_name(c, true)]).collect();
        earlier.extend([e2::ef_dir_name(false).to_string(), e2::ef_dir_name(true).to_string()]);
        earlier.extend(crate::e3::E3Set::ALL.map(|s| s.dir_name().to_string()));
        let names: std::collections::HashSet<&str> = E4Set::ALL.iter().map(|s| s.dir_name()).collect();
        assert_eq!(names.len(), 4);
        for s in E4Set::ALL {
            assert!(!earlier.contains(s.dir_name()), "{}", s.dir_name());
        }
    }

    /// Part E4's registration, frozen before any of its sets was rendered: the
    /// text above its result has this sha256 (draft r2, as the engineering review
    /// approved it on 2026-11-28). Only this test reads it; the scorer never
    /// does.
    const REGISTRATION: &str = "docs/results/perception_part_e4_preregistration.md";
    const REGISTRATION_SHA256: &str = "78a8f453a57ce9961bec878766584c130fa08e9727e42c3b543535959bf392b5";
    /// The result (E4.8), appended after one blank line once the one scoring
    /// run had ended, and its sha256.
    const RESULT_HEADING: &str = "## E4.8 Result";
    const RESULT_SHA256: &str = "0d552ef5e26fcf889074dd042d4f3da174da42cc3689f65d50fc0b2d94805279";

    /// The registration is its frozen text, then one blank line, then the
    /// result (E4.8) to the end, and nothing else.
    #[test]
    fn the_registration_is_its_frozen_text_plus_its_result() {
        let doc = String::from_utf8(std::fs::read(format!("{}/../../../{REGISTRATION}", env!("CARGO_MANIFEST_DIR"))).unwrap()).unwrap();
        let at = doc.find(&format!("\n\n{RESULT_HEADING}")).expect("the result (E4.8)");
        let (frozen, result) = (&doc[..at + 1], &doc[at + 2..]);
        assert_eq!(crate::cloud_file::sha256_hex(frozen.as_bytes()), REGISTRATION_SHA256, "the frozen text");
        assert_eq!(crate::cloud_file::sha256_hex(result.as_bytes()), RESULT_SHA256, "E4.8 as approved");
        assert_eq!(format!("{frozen}\n{result}"), doc, "nothing else");
    }

    /// Each of the four sets has exactly one "as scripted" pin, with its
    /// frames and two sha256 digests, and nothing else is pinned.
    #[test]
    fn the_four_sets_are_pinned_once_each() {
        let pins = pins();
        for s in E4Set::ALL {
            let p = pin_for(&pins, s).unwrap();
            assert!(p.frames > 0 && door_leaf::is_sha256(&p.sha256) && door_leaf::is_sha256(&p.scripts_sha256), "{p:?}");
        }
        assert_eq!(pins.len(), E4Set::ALL.len());
    }

    /// A set without its pin is refused; a pin is found once, and twice is
    /// refused.
    #[test]
    fn a_set_without_its_pin_is_refused() {
        for s in E4Set::ALL {
            assert!(pin_for(&[], s).is_err(), "{}", s.name());
        }
        let one = |set: &str| leaf_retrain::Pin { set: set.into(), condition: "as scripted".into(), frames: 1, sha256: "a".repeat(64), scripts_sha256: "b".repeat(64) };
        assert!(pin_for(&[one("E-I")], E4Set::I).is_ok() && pin_for(&[one("E-I")], E4Set::J).is_err());
        assert!(pin_for(&[one("E-K"), one("E-K")], E4Set::K).is_err(), "two pins: refused");
    }

    /// A visit's return: left after the true exit (and whether the identity
    /// is hers there), blocked (InBathroom at the exit and never left), or not
    /// InBathroom at the exit (left before, or never entered).
    #[test]
    fn a_return_is_left_blocked_or_not_in_the_bathroom() {
        use PersonState::{InBathroom as B, Walking as W};
        let t: Vec<f32> = (0..8).map(|i| i as f32 * 0.2).collect();
        let truth = [Some(W), Some(B), Some(B), Some(B), Some(W), Some(W), Some(W), Some(W)].to_vec();
        let gap = [None, None, None, None, Some(0.3), Some(1.5), Some(0.2), Some(0.2)].to_vec();
        let conf = |v: [PersonState; 8]| v.map(Some).to_vec();
        let left = return_of(&t, &truth, &conf([W, W, B, B, B, B, W, W]), &gap).unwrap();
        assert_eq!(left, Return::Left { after_s: t[6] - t[4], hers: true }, "left on frame 6, the true exit frame 4");
        assert!(matches!(return_of(&t, &truth, &conf([W, W, B, B, B, W, W, W]), &gap).unwrap(), Return::Left { hers: false, .. }), "taken for her: a figure 1.5 m off");
        assert_eq!(return_of(&t, &truth, &conf([W, W, B, B, B, B, B, B]), &gap).unwrap(), Return::Blocked);
        assert_eq!(return_of(&t, &truth, &conf([W, W, B, W, W, W, W, W]), &gap).unwrap(), Return::NotInBathroom, "left before the exit");
        assert!(return_of(&t, &truth[..7], &conf([W; 8]), &gap).is_err());
        let r = [left, Return::Blocked, Return::Left { after_s: 5.2, hers: true }, Return::Left { after_s: 5.0, hers: true }, Return::NotInBathroom];
        assert_eq!((blocked(&r), late_returns(&r)), (1, 1), "5.0 s is not later than 5 s");
    }

    /// (I1): only visits that fail under C1 and pass under the cell are new;
    /// the count bars are non-inferiority, equal passing.
    #[test]
    fn the_bars_compare_c1_with_the_cell_on_the_same_visits() {
        assert_eq!(no_new(&[true, true, false, false], &[true, false, true, false]), [1]);
        assert!(at_most(1, 1) && at_most(0, 7) && !at_most(2, 1));
        assert_eq!(L1_AT_LEAST, 46);
    }
}
