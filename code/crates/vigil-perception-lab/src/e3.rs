//! Part E3 (docs/results/perception_part_e3_preregistration.md): the cell
//! under M1 tested once on two fresh sets. E-G is built as Part E2's E-F (the
//! long stay with a carer arriving at the bathroom door a minute before the
//! long-stay alert), on its own seeds; E-H as Part E2's E2-C (Part E's E-C, the
//! carer at the door while the resident is inside), on its own seeds. E-G is
//! judged by E-F's three bar lines for the cell (`e2`), E-H by bar (c) as
//! non-inferiority to what ships today, M0 under P0 (`non_inferior`). Nothing
//! here is scored until the sets are rendered and pinned
//! (`vigil_perception_eval --part-e3-render`, `--part-e3-score`).

use crate::door_leaf;
use crate::e2;
use crate::episodes::{Episode, Transitions, VisitScript};
use crate::leaf_retrain::{self, EC_CARER, EC_STAY_S};
use crate::stage::Lab;

/// Part E3's two sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum E3Set {
    G,
    H,
}

impl E3Set {
    pub const ALL: [E3Set; 2] = [E3Set::G, E3Set::H];

    pub fn name(self) -> &'static str {
        match self {
            E3Set::G => "E-G",
            E3Set::H => "E-H",
        }
    }

    pub fn tag(self) -> &'static str {
        match self {
            E3Set::G => "eg",
            E3Set::H => "eh",
        }
    }

    /// Visit k is seeded `seed_base() + k`.
    pub fn seed_base(self) -> u64 {
        match self {
            E3Set::G => 16_600,
            E3Set::H => 16_700,
        }
    }

    /// How many visits it holds: E-G as E-F (8 residents x `e2::EF_SEEDS` seeds
    /// x 2 arrangements), E-H as E2-C (8 residents x `door_leaf::VISIT_SEEDS`
    /// seeds x 2 arrangements).
    pub fn len(self) -> usize {
        let residents = crate::sampler::RESIDENT_IDS as usize;
        match self {
            E3Set::G => residents * e2::EF_SEEDS as usize * 2,
            E3Set::H => residents * door_leaf::VISIT_SEEDS as usize * 2,
        }
    }

    /// Each visit's script: E-F's for E-G, E2-C's for E-H.
    pub fn script(self) -> VisitScript {
        match self {
            E3Set::G => VisitScript { stay_s: e2::EF_STAY_S, companion: Some(e2::EF_CARER), transitions: Transitions::Snapped },
            E3Set::H => VisitScript { stay_s: EC_STAY_S, companion: Some(EC_CARER), transitions: Transitions::Snapped },
        }
    }

    /// Its cache directory under --data, never a Part E or E2 cache's name.
    pub fn dir_name(self) -> &'static str {
        match self {
            E3Set::G => "part_e3_eg",
            E3Set::H => "part_e3_eh",
        }
    }
}

/// The visits of `set`, visit k seeded `set.seed_base()` + k, ids its tag + k,
/// built as Part E2 builds E-F and E2-C (`door_leaf::visits_seeded_n`).
pub fn visits(lab: &Lab, set: E3Set) -> Result<Vec<Episode>, String> {
    let (base, tag) = (set.seed_base(), set.tag());
    let id = |k: u64| (base + k, format!("{tag}{k:02}"));
    let seeds = match set {
        E3Set::G => e2::EF_SEEDS,
        E3Set::H => door_leaf::VISIT_SEEDS,
    };
    door_leaf::visits_seeded_n(lab, seeds, id, |_| set.script())
}

/// Part E3's pins: each set's frames and the sha256 of its frames.u8 and
/// scripts.tsv, as (set, condition, frames, frames sha256, scripts sha256), the
/// condition "as scripted". Each line is the one its render printed
/// (`--part-e3-render`, once per set, from a clean worktree of 5c4012fa, the
/// commit that landed the registration), landed by the sets' pins row (E3.6
/// step 4) before any model ran on either set. The scorer refuses a set
/// without its pin, and a cache unlike it.
pub const E3_PINS: &[(&str, &str, usize, &str, &str)] = &[
    ("E-G", "as scripted", 687308, "04ab624eb509b34d283cb98a83dbc875729c1c679d00993a7d6775eab751a57b", "791ee727c0c50c80881e3a4130e589cfb1eba341d58792172b314829cd10b3c7"),
    ("E-H", "as scripted", 70035, "9fb9e998ad1c6342a77766be6a915e411d099508d9610c1411a321dab6574e06", "8195de5409f32ff19d633e7b40985ba7d34936c6f04ba7f962174816cdf65dc5"),
];

pub fn pins() -> Vec<leaf_retrain::Pin> {
    E3_PINS.iter().map(|r| leaf_retrain::Pin { set: r.0.into(), condition: r.1.into(), frames: r.2, sha256: r.3.into(), scripts_sha256: r.4.into() }).collect()
}

/// The one pin of `set` ("as scripted"): refused if there is none, or two.
pub fn pin_for(pins: &[leaf_retrain::Pin], set: E3Set) -> Result<&leaf_retrain::Pin, String> {
    let mut hit = pins.iter().filter(|p| p.set == set.name() && p.condition == "as scripted");
    match (hit.next(), hit.next()) {
        (Some(p), None) => Ok(p),
        (None, _) => Err(format!("Part E3 pins nothing for {}: no pin, no scoring", set.name())),
        _ => Err(format!("Part E3 pins {} twice", set.name())),
    }
}

/// E-H's bar (c), by non-inferiority (E3.3): the cell's (wrong hand-overs,
/// premature exits) each at most what ships today has on the same visits.
pub fn non_inferior(cell: (usize, usize), shipped: (usize, usize)) -> bool {
    cell.0 <= shipped.0 && cell.1 <= shipped.1
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Part E3's registration, frozen before any of its sets is rendered: the
    /// text above its result has this sha256 (draft r3, as the engineering review
    /// approved it on 2026-11-26). Only this test reads it; the scorer never
    /// does.
    const REGISTRATION: &str = "docs/results/perception_part_e3_preregistration.md";
    const REGISTRATION_SHA256: &str = "7edfae5fb9ff037219ade039027617ae1f018f23970099b6bd49d3d19b60245d";
    /// The result (E3.8), appended after one blank line once the one scoring
    /// run had ended, and its sha256.
    const RESULT_HEADING: &str = "## E3.8 Result";
    const RESULT_SHA256: &str = "2d0bab4649f40b950615430e98b3053329acb9f41972cf0a9b64e56e53728039";

    /// The registration is its frozen text, then one blank line, then the
    /// result (E3.8) to the end, and nothing else.
    #[test]
    fn the_registration_is_its_frozen_text_plus_its_result() {
        let doc = String::from_utf8(std::fs::read(format!("{}/../../../{REGISTRATION}", env!("CARGO_MANIFEST_DIR"))).unwrap()).unwrap();
        let at = doc.find(&format!("\n\n{RESULT_HEADING}")).expect("the result (E3.8)");
        let (frozen, result) = (&doc[..at + 1], &doc[at + 2..]);
        assert_eq!(crate::cloud_file::sha256_hex(frozen.as_bytes()), REGISTRATION_SHA256, "the frozen text");
        assert_eq!(crate::cloud_file::sha256_hex(result.as_bytes()), RESULT_SHA256, "E3.8 as approved");
        assert_eq!(format!("{frozen}\n{result}"), doc, "nothing else");
    }

    /// E-G is built as E-F and E-H as E2-C, each on its own seeds, and both
    /// ranges are clear of every range Part E2's test of this name checks
    /// (`e2::seed_ranges`, E-F's 16500 + k among them) and of each other.
    #[test]
    fn the_sets_have_their_sizes_scripts_and_disjoint_seed_ranges() {
        assert_eq!(E3Set::ALL.map(|s| s.len()), [96, 48]);
        assert_eq!(E3Set::G.len(), e2::E2Set::F.len());
        assert_eq!(E3Set::H.len(), e2::E2Set::C.len());
        assert_eq!(E3Set::G.script(), VisitScript { stay_s: e2::EF_STAY_S, companion: Some(e2::EF_CARER), transitions: Transitions::Snapped });
        assert_eq!(E3Set::H.script(), VisitScript { stay_s: EC_STAY_S, companion: Some(EC_CARER), transitions: Transitions::Snapped });
        let range = |b: u64, n: usize| b..b + n as u64;
        let earlier = e2::seed_ranges();
        assert!(earlier.iter().any(|(n, r)| n == "E-F" && *r == (16_500..16_596)), "E-F's range is among them");
        let ours: Vec<(&str, std::ops::Range<u64>)> = E3Set::ALL.iter().map(|s| (s.name(), range(s.seed_base(), s.len()))).collect();
        for (an, a) in &ours {
            for (bn, b) in earlier.iter().map(|(n, r)| (n.as_str(), r)).chain(ours.iter().filter(|(n, _)| n != an).map(|(n, r)| (*n, r))) {
                assert!(a.end <= b.start || b.end <= a.start, "{an} {a:?} and {bn} {b:?} overlap");
            }
        }
    }

    /// No E3 cache takes a Part E or Part E2 cache's name.
    #[test]
    fn no_e3_cache_has_an_earlier_caches_name() {
        let mut earlier: std::collections::HashSet<String> = leaf_retrain::CONDITIONS.iter().flat_map(|c| [c.dir_name(), c.smoke_dir_name(), e2::cache_dir_name(c, false), e2::cache_dir_name(c, true)]).collect();
        earlier.extend([e2::ef_dir_name(false).to_string(), e2::ef_dir_name(true).to_string()]);
        for s in E3Set::ALL {
            assert!(!earlier.contains(s.dir_name()), "{}", s.dir_name());
        }
        assert_ne!(E3Set::G.dir_name(), E3Set::H.dir_name());
    }

    /// Each set has its one pin, "as scripted", with its frames and two sha256
    /// digests; nothing else is pinned.
    #[test]
    fn e_g_and_e_h_are_pinned_once_each() {
        let pins = pins();
        for s in E3Set::ALL {
            let p = pin_for(&pins, s).unwrap();
            assert!(p.frames > 0 && door_leaf::is_sha256(&p.sha256) && door_leaf::is_sha256(&p.scripts_sha256), "{p:?}");
        }
        assert_eq!(pins.len(), E3Set::ALL.len());
    }

    /// A set without its pin is refused; a pin is found once, and twice is
    /// refused.
    #[test]
    fn a_set_without_its_pin_is_refused() {
        for s in E3Set::ALL {
            assert!(pin_for(&[], s).is_err(), "{}", s.name());
        }
        let one = |set: &str| leaf_retrain::Pin { set: set.into(), condition: "as scripted".into(), frames: 1, sha256: "a".repeat(64), scripts_sha256: "b".repeat(64) };
        let pinned = vec![one("E-G")];
        assert!(pin_for(&pinned, E3Set::G).is_ok() && pin_for(&pinned, E3Set::H).is_err());
        assert!(pin_for(&[one("E-G"), one("E-G")], E3Set::G).is_err(), "two pins: refused");
    }

    /// Bar (c) by non-inferiority: at most as many wrong hand-overs and at most
    /// as many premature exits as M0 under P0; equal passes, either count more fails.
    #[test]
    fn bar_c_is_non_inferiority_to_what_ships_today() {
        assert!(non_inferior((7, 5), (43, 43)));
        assert!(non_inferior((43, 43), (43, 43)), "equal counts pass");
        assert!(!non_inferior((44, 0), (43, 43)), "more wrong hand-overs fail");
        assert!(!non_inferior((0, 44), (43, 43)), "more premature exits fail");
        assert!(non_inferior((0, 0), (0, 0)));
    }
}
