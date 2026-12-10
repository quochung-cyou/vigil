//! Part E5 (docs/results/perception_part_e5_preregistration.md): exclusive
//! keypoint peaks (K, `vigil_perception::decode::DecodeConfig::exclusive_keypoints`)
//! and the placement check (P, `vigil_perception::PerceptionConfig::joint_check_m`)
//! on the shipped configuration under M1, tested once on four fresh sets
//! built as earlier parts' sets on new seeds:
//! - E-M as E-J (E-H's, E2-C's script: a carer at the bathroom door during a
//!   short stay);
//! - E-N as E-K (E2-D's: a carer or a visitor in the room, 1.5-3 m from the
//!   door);
//! - E-O as E2-A (Part E's E-A episodes: falls, bed exits and the walking
//!   aid), the bathroom door with no leaf (E-A's "no leaf", `Door::Gap`);
//! - E-P as E-L (E2-B's, as scripted: bathroom visits with no one else in
//!   the room).
//!
//! E-M, E-N and E-P are built here (`visits`); E-O's episodes are Part E's
//! E-A episodes, built by the evaluator as Part E2 builds E2-A, from
//! `E5Set::O.seed_base()`. Nothing here is scored until the sets are rendered
//! and pinned (`vigil_perception_eval --part-e5-render`, `--part-e5-check`).

use crate::door_leaf;
use crate::episodes::{Episode, Transitions, VisitScript, VISIT_STAY_S};
use crate::leaf_retrain::{self, EC_CARER, EC_STAY_S};
use crate::stage::Lab;

/// Part E5's four sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum E5Set {
    M,
    N,
    O,
    P,
}

impl E5Set {
    pub const ALL: [E5Set; 4] = [E5Set::M, E5Set::N, E5Set::O, E5Set::P];

    pub fn name(self) -> &'static str {
        match self {
            E5Set::M => "E-M",
            E5Set::N => "E-N",
            E5Set::O => "E-O",
            E5Set::P => "E-P",
        }
    }

    pub fn tag(self) -> &'static str {
        match self {
            E5Set::M => "em",
            E5Set::N => "en",
            E5Set::O => "eo",
            E5Set::P => "ep",
        }
    }

    /// Visit or episode k is seeded `seed_base() + k`.
    pub fn seed_base(self) -> u64 {
        match self {
            E5Set::M => 19_000,
            E5Set::N => 19_100,
            E5Set::O => 19_200,
            E5Set::P => 19_300,
        }
    }

    /// E-M, E-N and E-P: 8 residents × `door_leaf::VISIT_SEEDS` × 2
    /// arrangements; E-O: Part E's E-A size.
    pub fn len(self) -> usize {
        match self {
            E5Set::O => leaf_retrain::Set::EA.len(),
            _ => crate::sampler::RESIDENT_IDS as usize * door_leaf::VISIT_SEEDS as usize * 2,
        }
    }

    /// Visit k's script (E-M, E-N, E-P): E2-C's for E-M, E2-D's for E-N (its
    /// companion by k, `leaf_retrain::ed_companion`), Part B's for E-P. E-O
    /// is episodes, not visits: None.
    pub fn script(self, k: u64) -> Option<VisitScript> {
        match self {
            E5Set::M => Some(VisitScript { stay_s: EC_STAY_S, companion: Some(EC_CARER), transitions: Transitions::Snapped }),
            E5Set::N => Some(VisitScript { stay_s: VISIT_STAY_S, companion: Some(leaf_retrain::ed_companion(k)), transitions: Transitions::Snapped }),
            E5Set::O => None,
            E5Set::P => Some(VisitScript::PART_B),
        }
    }

    /// Its cache directory under --data, never an earlier part's cache's name.
    pub fn dir_name(self) -> &'static str {
        match self {
            E5Set::M => "part_e5_em",
            E5Set::N => "part_e5_en",
            E5Set::O => "part_e5_eo",
            E5Set::P => "part_e5_ep",
        }
    }
}

/// The visits of E-M, E-N or E-P, visit k seeded `set.seed_base()` + k, ids
/// its tag + k, built as Part E4 builds its sets (`door_leaf::visits_seeded_n`).
/// E-O is built by the evaluator (Part E's E-A episodes): refused here.
pub fn visits(lab: &Lab, set: E5Set) -> Result<Vec<Episode>, String> {
    if set == E5Set::O {
        return Err("E-O is Part E's E-A episodes, built by the evaluator".into());
    }
    let (base, tag) = (set.seed_base(), set.tag());
    let id = |k: u64| (base + k, format!("{tag}{k:02}"));
    door_leaf::visits_seeded_n(lab, door_leaf::VISIT_SEEDS, id, |k| set.script(k).expect("a visit set"))
}

/// E-O's bathroom door: E-A's "no leaf" condition.
pub const EO_DOOR: door_leaf::Door = door_leaf::Door::Gap;

/// P's threshold (`PerceptionConfig::joint_check_m`), m, fixed in E5.0 from
/// E2-C's single-person joint placements (p99.9 0.61 m, maximum 0.67 m).
pub const JOINT_CHECK_M: f32 = 1.0;

/// Part E5's pins: (set, condition, frames, frames sha256, scripts sha256),
/// the condition "as scripted" (E-O: "no leaf"). Each line is its landing
/// check's (`--part-e5-check`, E5.6 step 4, at 7591b045, the commit that
/// landed E5's tool row) and the line its render printed
/// (`--part-e5-render`, once per set, from commit 08c650b6, tree 96ea95b2,
/// + patch sha256 be3c7dd2, E5.6 step 2). They are landed by the sets' pins
/// row (E5.6 step 5) before any model ran on any set. The scorer refuses a
/// set without its pin, and a cache unlike it.
pub const E5_PINS: &[(&str, &str, usize, &str, &str)] = &[
    ("E-M", "as scripted", 70002, "a7056d1b16bf4cf6bc8806187db53046d0a5c83b726c10f1397d1cb7e3947a80", "8f7576970105fb5ba0429efacedeb0b204e619ac0cda92f6390f496cf322c4cd"),
    ("E-N", "as scripted", 41281, "0417e1adf4c15363964ee07a84bf33131896c430004925b55f00d49a4e2b6203", "3911543522b14d7e63069adfa91ab529e4bd5305015db17f8c4905b98de83e98"),
    ("E-O", "no leaf", 18837, "7ea5d7f80caec2ff6ead69c05256e51f215e708bb78ddc580d6f124bcde89a9a", "2e47dfbfe2605db7ada133a4c4cf39a07fe4461861191e827e010dbceb428370"),
    ("E-P", "as scripted", 41271, "d0006eceec264cd806fa0a02b2fa1b5297082263b79719b183196bf81b626dab", "056f95d9fefb87dc8e795a42bc1ecd38262f8a5c91d451806ba33cbb085c3c38"),
];

/// Each set's condition name in its pin.
pub fn condition(set: E5Set) -> &'static str {
    if set == E5Set::O {
        "no leaf"
    } else {
        "as scripted"
    }
}

pub fn pins() -> Vec<leaf_retrain::Pin> {
    E5_PINS.iter().map(|r| leaf_retrain::Pin { set: r.0.into(), condition: r.1.into(), frames: r.2, sha256: r.3.into(), scripts_sha256: r.4.into() }).collect()
}

/// The one pin of `set`: refused if there is none, or two.
pub fn pin_for(pins: &[leaf_retrain::Pin], set: E5Set) -> Result<&leaf_retrain::Pin, String> {
    let mut hit = pins.iter().filter(|p| p.set == set.name() && p.condition == condition(set));
    match (hit.next(), hit.next()) {
        (Some(p), None) => Ok(p),
        (None, _) => Err(format!("Part E5 pins nothing for {}: no pin, no scoring", set.name())),
        _ => Err(format!("Part E5 pins {} twice", set.name())),
    }
}

/// Every seed range Part E5's sets must stay clear of, by name:
/// - Part E4's list (`e4::seed_ranges`: Part E2's test's, Part E3's, N-44
///   cycle 2's, the datasets', row T's and Part W's as its registration
///   r2-a1 had them) and Part E4's own four sets;
/// - Part W's own ranges as its code on main holds them (`wsets::own_seed_ranges`);
/// - REALVIDEO's simulated sets (docs/results/perception_realvideo_preregistration.md,
///   RV.2.3), which have no code on main.
pub fn seed_ranges() -> Vec<(String, std::ops::Range<u64>)> {
    let mut named = crate::e4::seed_ranges();
    for s in crate::e4::E4Set::ALL {
        named.push((format!("Part E4 {}", s.name()), s.seed_base()..s.seed_base() + s.len() as u64));
    }
    named.extend(crate::wsets::own_seed_ranges().into_iter().map(|(n, r)| (format!("Part W (wsets) {n}"), r)));
    for (n, r) in [
        ("D3", 27_000..27_003),
        ("R-NA", 27_100..27_172),
        ("R-NB", 27_200..27_248),
        ("R-NC", 27_300..27_348),
        ("R-ND", 27_400..27_448),
        ("R-NE", 27_500..27_503),
        ("R-NF", 27_600..27_696),
        ("R-A", 27_700..27_701),
        ("R-B", 27_800..27_801),
        ("R-C", 27_900..27_901),
        ("diagnosis", 28_000..28_100),
        ("R-T", 28_100..28_170),
    ] {
        named.push((format!("REALVIDEO {n}"), r));
    }
    named
}

#[cfg(test)]
mod tests {
    use super::*;

    /// E-M is built as E-J (E-H, E2-C), E-N as E-K (E2-D), E-O as E2-A
    /// (Part E's E-A) and E-P as E-L (E2-B), each on its own seeds; every
    /// range is clear of every range named in `seed_ranges` (Part E4's list
    /// and Part E4's sets) and of each other.
    #[test]
    fn the_sets_have_their_sizes_scripts_and_disjoint_seed_ranges() {
        use crate::e4::E4Set;
        assert_eq!(E5Set::ALL.map(|s| s.len()), [48, 48, 72, 48]);
        assert_eq!(E5Set::M.len(), E4Set::J.len());
        assert_eq!((E5Set::N.len(), E5Set::P.len()), (E4Set::K.len(), E4Set::L.len()));
        assert_eq!(E5Set::O.len(), crate::e2::E2Set::A.len());
        for k in 0..48 {
            assert_eq!(E5Set::M.script(k), Some(E4Set::J.script(k)));
            assert_eq!(E5Set::N.script(k), Some(E4Set::K.script(k)));
            assert_eq!(E5Set::P.script(k), Some(E4Set::L.script(k)));
        }
        assert_eq!(E5Set::O.script(0), None);
        assert_eq!(EO_DOOR, door_leaf::Door::Gap);
        let earlier = seed_ranges();
        for name in ["E-F", "Part E3 E-G", "Part E3 E-H", "row T", "Part W: W-NF", "Part W: further diagnosis", "N-44 cycle 2's development sets", "Part E4 E-I", "Part E4 E-J", "Part E4 E-K", "Part E4 E-L", "Part W (wsets) W-NF", "Part W (wsets) diagnosis reserve", "REALVIDEO R-NF", "REALVIDEO R-T"] {
            assert!(earlier.iter().any(|(n, _)| n == name), "{name} is among them");
        }
        let range = |s: E5Set| s.seed_base()..s.seed_base() + s.len() as u64;
        for a in E5Set::ALL {
            let ra = range(a);
            for (bn, rb) in earlier.iter().cloned().chain(E5Set::ALL.iter().filter(|b| **b != a).map(|b| (b.name().to_string(), range(*b)))) {
                assert!(ra.end <= rb.start || rb.end <= ra.start, "{} {ra:?} and {bn} {rb:?} overlap", a.name());
            }
        }
    }

    /// Part E5's registration and its two amendments, each frozen before any
    /// model ran on any E5 frame, as the engineering review approved them: r3
    /// (2026-11-28), Amendment 1 (2026-11-29, before any scorer code) and
    /// Amendment 2 (2026-11-29, before scorer r2). Only this test reads them;
    /// the scorer never does.
    const REGISTRATION: [(&str, &str); 3] = [
        ("docs/results/perception_part_e5_preregistration.md", "8b6808690d7bac1152a5a15665a523e1ce0e7890678d50c83b3e7fca9840fe54"),
        ("docs/results/perception_part_e5_amendment_1.md", "6290053147980854aa23961cc5c4e7ce823ad083fb93655911f133ec31d00c5c"),
        ("docs/results/perception_part_e5_amendment_2.md", "057498a54e73f8e9679b1e831c7250eddfe43d6b4a6fe8105a856273b6a4b9f0"),
    ];

    /// Each of the three texts is its frozen text, byte for byte.
    #[test]
    fn the_registration_and_its_amendments_are_their_frozen_texts() {
        for (path, sha) in REGISTRATION {
            let bytes = std::fs::read(format!("{}/../../../{path}", env!("CARGO_MANIFEST_DIR"))).unwrap_or_else(|e| panic!("{path}: {e}"));
            assert_eq!(crate::cloud_file::sha256_hex(&bytes), sha, "{path}");
        }
    }

    /// No E5 cache takes an earlier part's cache's name, nor another E5 set's.
    #[test]
    fn no_e5_cache_has_an_earlier_caches_name() {
        let mut earlier: std::collections::HashSet<String> = leaf_retrain::CONDITIONS.iter().flat_map(|c| [c.dir_name(), c.smoke_dir_name(), crate::e2::cache_dir_name(c, false), crate::e2::cache_dir_name(c, true)]).collect();
        earlier.extend([crate::e2::ef_dir_name(false).to_string(), crate::e2::ef_dir_name(true).to_string()]);
        earlier.extend(crate::e3::E3Set::ALL.map(|s| s.dir_name().to_string()));
        earlier.extend(crate::e4::E4Set::ALL.map(|s| s.dir_name().to_string()));
        let names: std::collections::HashSet<&str> = E5Set::ALL.iter().map(|s| s.dir_name()).collect();
        assert_eq!(names.len(), 4);
        for s in E5Set::ALL {
            assert!(!earlier.contains(s.dir_name()), "{}", s.dir_name());
        }
    }

    /// Each of the four sets has exactly one pin, under its own condition
    /// (E-O "no leaf", the rest "as scripted"), with its frames and two
    /// sha256 digests, and nothing else is pinned.
    #[test]
    fn the_four_sets_are_pinned_once_each() {
        let pins = pins();
        for s in E5Set::ALL {
            let p = pin_for(&pins, s).unwrap();
            assert!(p.condition == condition(s) && p.frames > 0 && door_leaf::is_sha256(&p.sha256) && door_leaf::is_sha256(&p.scripts_sha256), "{p:?}");
        }
        assert_eq!(pins.len(), E5Set::ALL.len());
    }

    /// A set without its pin is refused; a pin is found once, under its set's
    /// condition, and twice is refused.
    #[test]
    fn a_set_without_its_pin_is_refused() {
        for s in E5Set::ALL {
            assert!(pin_for(&[], s).is_err(), "{}", s.name());
        }
        let one = |set: &str, condition: &str| leaf_retrain::Pin { set: set.into(), condition: condition.into(), frames: 1, sha256: "a".repeat(64), scripts_sha256: "b".repeat(64) };
        assert!(pin_for(&[one("E-M", "as scripted")], E5Set::M).is_ok() && pin_for(&[one("E-M", "as scripted")], E5Set::N).is_err());
        assert!(pin_for(&[one("E-O", "no leaf")], E5Set::O).is_ok() && pin_for(&[one("E-O", "as scripted")], E5Set::O).is_err());
        assert!(pin_for(&[one("E-N", "as scripted"), one("E-N", "as scripted")], E5Set::N).is_err(), "two pins: refused");
    }
}
