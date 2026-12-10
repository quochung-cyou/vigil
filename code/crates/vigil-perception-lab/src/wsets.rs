//! Part W's non-inferiority sets (docs/results/perception_m2_preregistration.md
//! W.3.2): Part E2's six scripts on fresh seeds, to score M2 against M1 under
//! the shipped cell on the same visits. W-NA to W-NE are E2-A to E2-E's
//! scripts (Part E's E-A to E-E), W-NF is E-F's (Part E3's E-G); E3's E-H is
//! E2-C's script, so W-NC carries its bar. They are built by E2's own builders
//! at these bases (`e2::visits`; W-NA's episodes as the eval builds E2-A's)
//! and rendered as E2 renders its sets, into caches named part_w_*
//! (`vigil_perception_eval --part-w-render`). Nothing here is scored until the
//! sets are rendered and pinned (`W_PINS`).
//!
//! A later part draws the same scripts on its own seeds through `Drawn`
//! (the real-video plan's R-NA to R-NF, `rv`), with its pins found by
//! `pin_of` and its seeds checked by `clashes`.

use crate::e2::{self, E2Set};
use crate::leaf_retrain::{self, Condition, Set};
use std::ops::Range;

/// Part W's six non-inferiority sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WSet {
    NA,
    NB,
    NC,
    ND,
    NE,
    NF,
}

impl WSet {
    pub const ALL: [WSet; 6] = [WSet::NA, WSet::NB, WSet::NC, WSet::ND, WSet::NE, WSet::NF];

    pub fn name(self) -> &'static str {
        match self {
            WSet::NA => "W-NA",
            WSet::NB => "W-NB",
            WSet::NC => "W-NC",
            WSet::ND => "W-ND",
            WSet::NE => "W-NE",
            WSet::NF => "W-NF",
        }
    }

    pub fn named(s: &str) -> Option<WSet> {
        WSet::ALL.into_iter().find(|w| w.name() == s)
    }

    /// The prefix of its episodes' and visits' ids.
    pub fn tag(self) -> &'static str {
        match self {
            WSet::NA => "wna",
            WSet::NB => "wnb",
            WSet::NC => "wnc",
            WSet::ND => "wnd",
            WSet::NE => "wne",
            WSet::NF => "wnf",
        }
    }

    /// The Part E2 set whose script and builder it reuses.
    pub fn e2(self) -> E2Set {
        match self {
            WSet::NA => E2Set::A,
            WSet::NB => E2Set::B,
            WSet::NC => E2Set::C,
            WSet::ND => E2Set::D,
            WSet::NE => E2Set::E,
            WSet::NF => E2Set::F,
        }
    }

    /// The Part E set whose conditions it renders (W-NF: none, E-F's one).
    pub fn part_e(self) -> Option<Set> {
        self.e2().part_e()
    }

    /// Episode or visit k is seeded `seed_base() + k` (the registration's W.3).
    pub fn seed_base(self) -> u64 {
        match self {
            WSet::NA => 24_400,
            WSet::NB => 24_500,
            WSet::NC => 24_600,
            WSet::ND => 24_700,
            WSet::NE => 24_800,
            WSet::NF => 25_000,
        }
    }

    /// As many episodes or visits as the E2 set it mirrors.
    pub fn len(self) -> usize {
        self.e2().len()
    }

    pub fn seeds(self) -> Range<u64> {
        self.seed_base()..self.seed_base() + self.len() as u64
    }

    /// Its conditions: Part E's for W-NA to W-NE (W-NA's four leaf
    /// conditions, W-NB's two), none for W-NF (one cache, as scripted).
    pub fn conditions(self) -> Vec<&'static Condition> {
        self.part_e().map_or_else(Vec::new, |s| leaf_retrain::conditions(s).collect())
    }

    /// Its cache directory under --data for one of its conditions (W-NA to
    /// W-NE): Part E's name with "part_w_" for "part_e_", so no Part W cache
    /// ever has a Part E or E2 cache's name.
    pub fn cache_dir_name(c: &Condition) -> String {
        c.dir_name().replacen("part_e_", "part_w_", 1)
    }

    /// W-NF's one cache directory.
    pub const NF_DIR: &'static str = "part_w_nf";

    /// This set as Part W draws it: its own name, ids, seeds and caches.
    pub fn drawn(self) -> Drawn {
        Drawn { script: self, part: "Part W", name: self.name(), tag: self.tag(), seed_base: self.seed_base(), prefix: "part_w_" }
    }
}

/// One of W.3.2's sets as a part draws it on its own seeds: Part W's own
/// (`WSet::drawn`), or a later part's on fresh seeds (the real-video plan's
/// R-NA to R-NF, `rv::RvSet::drawn`). Its script, size and conditions are
/// `script`'s, built by the same builders. Its name, ids, seeds and caches
/// are its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Drawn {
    /// The Part W set whose script it draws.
    pub script: WSet,
    /// The part that registered it, for its caches' signatures and its messages.
    pub part: &'static str,
    pub name: &'static str,
    /// The prefix of its episodes' and visits' ids.
    pub tag: &'static str,
    /// Episode or visit k is seeded `seed_base + k`.
    pub seed_base: u64,
    /// Its caches' prefix, in place of Part E's "part_e_".
    pub prefix: &'static str,
}

impl Drawn {
    pub fn len(&self) -> usize {
        self.script.len()
    }

    pub fn seeds(&self) -> Range<u64> {
        self.seed_base..self.seed_base + self.len() as u64
    }

    pub fn conditions(&self) -> Vec<&'static Condition> {
        self.script.conditions()
    }

    /// Its cache directory under --data for one of its conditions: Part E's
    /// name with its prefix for "part_e_".
    pub fn cache_dir_name(&self, c: &Condition) -> String {
        c.dir_name().replacen("part_e_", self.prefix, 1)
    }

    /// The one cache of a set that draws W-NF's script: its prefix, then "nf".
    pub fn nf_dir(&self) -> String {
        format!("{}nf", self.prefix)
    }

    /// Its caches' conditions by name, in the scorer's order: W-NF's script
    /// one "as scripted", every other its Part E conditions.
    pub fn condition_names(&self) -> Vec<&'static str> {
        if self.script == WSet::NF {
            return vec!["as scripted"];
        }
        self.conditions().iter().map(|c| c.name).collect()
    }
}

/// The one pin of (set, condition) among `pins`, `part` the part that pins
/// it: refused if there is none, or two.
pub fn pin_of<'p>(pins: &'p [leaf_retrain::Pin], part: &str, set: &str, cond: &str) -> Result<&'p leaf_retrain::Pin, String> {
    let mut hit = pins.iter().filter(|p| p.set == set && p.condition == cond);
    match (hit.next(), hit.next()) {
        (Some(p), None) => Ok(p),
        (None, _) => Err(format!("{part} pins nothing for {set} {cond}: no pin, no scoring")),
        _ => Err(format!("{part} pins {set} {cond} twice")),
    }
}

/// Part W's pins: (set, condition, frames, frames.u8 sha256, scripts.tsv
/// sha256), each the line its render printed, landed by Part W's pins
/// amendment (the registration's Amendment 6) before any model runs on the
/// set. The scorer refuses a set without its pin, or unlike it.
pub const W_PINS: &[(&str, &str, usize, &str, &str)] = &[
    ("W-NA", "no leaf", 18883, "705c9380496b8b5c96d72c9b402f21dbfe2606dc2c24af46b48700576b459f77", "70da2e83517709d8e18ba12f30e685eb99cf648befa06b0458527a180b89cf53"),
    ("W-NA", "closed", 18883, "59c543567fdfb2eeecb07e4c3fd742a3f7c756b4d9046fe57fef696ea1be2b66", "1d665b81afb7b9b6cb507a0141d35ffa587897a38691ff137d5714c1028f90df"),
    ("W-NA", "ajar", 18883, "ed28f92878789a80766cf6767715da80d13bb01350c065d3a8d3c3a310950962", "40e19480b612b5f235ba45d8e3999f41bd761a0d743d6245a14eea136c83b615"),
    ("W-NA", "open", 18883, "72ee8ed9c2cd52018751d8ab7ca868bead7a640e8965d29ef8329eb5d95005de", "2c93811ffd5df0a06eee11456713353c3305caaefab2b0645869734a162f95fa"),
    ("W-NB", "no leaf", 41325, "3525f8b99ab266de3b1227d92891590b70ec0577c103f92f0eb04130c73ed4c0", "3b804c9ef6b785f2a66efb3b4f8465db01a056379227b4c74a4824abaa847385"),
    ("W-NB", "as scripted", 41325, "638a9abd99d495ce3f65a05047ff22ff08c77edfddf102bb3a1a7ec336c8849f", "4cfe5a847ceda84d146ea53a7f6d888d534caeca91b4d1a514b740a248d98a25"),
    ("W-NC", "as scripted", 70000, "f1c1db8e7008785b64caf61e2a7d092683a9910dac417e976a9a6b0e8eddd4f3", "e36cda0be033818fb99f5cb6b9c44b8e21d158e5ecad5353fe9e70a01aec1a8c"),
    ("W-ND", "as scripted", 41287, "b65a7ec92608cb0b755bb4b889fdffcaa69c5177d4046f42395e2e3a99a3d65c", "ce4a21c4a824c4ff93f91068535741d461d7f3235af571d3a83728ea28c51b00"),
    ("W-NE", "as scripted", 19659, "ea58f1aa2730d0ba0c6ff9d05fad023875343d7657d36e76baa322e4793cbeb4", "6aed2b4993af44f208afa1f20ffa9eeb0a2488220cd0e5fdb3a1cf35d27c043c"),
    ("W-NF", "as scripted", 687395, "7c3c3642f11a75efac63d05a4d4d22ad620c388ec041efa8e08aeacc0f95224f", "c750a8dc09f8937ea5984ce1edd67e0d65e6582ebea993e1f888f65e513e6468"),
];

/// M2's INT8 (code/target-percw/models-m2/vigilnet_int8.onnx), by the sha256
/// M2's pins amendment records (the registration's Amendment 3, W.5 step 4:
/// epoch 34's best.pt a33701f3…, exported on the CPU 2026-11-30). The scorer
/// refuses any other file. M1 is Part E's own pin
/// (`leaf_retrain::model_pins`, the leaf retrain's models table).
pub const M2_INT8_SHA256: Option<&str> = Some("26f794277ecc6970dd61d886078e47b3e2b687dc6b25c0ba5a9f2aaac9116a50");

pub fn pins() -> Vec<leaf_retrain::Pin> {
    W_PINS.iter().map(|r| leaf_retrain::Pin { set: r.0.into(), condition: r.1.into(), frames: r.2, sha256: r.3.into(), scripts_sha256: r.4.into() }).collect()
}

/// The seeds of the scorer's fixture (vigil_perception_eval's
/// part_w_fixture.rs: the test that holds `--part-w-score`'s outputs to the
/// code's before REALVIDEO's row R1). Not a set and never registered: Part
/// W's six scripts drawn whole on them, a few frames of the first episodes
/// rendered and scored by M1. Listed with Part W's own ranges, so every later
/// part's seed check keeps clear of them.
pub const SCORE_FIXTURE_SEEDS: Range<u64> = 29_000..29_600;

/// The fixture's seed base for the set drawing `w`'s script: 29000 + 100 × its place in `WSet::ALL`.
pub fn score_fixture_base(w: WSet) -> u64 {
    SCORE_FIXTURE_SEEDS.start + 100 * WSet::ALL.iter().position(|x| *x == w).unwrap_or(0) as u64
}

/// Part W's own seeds, by name (the registration's W.3 table): M2's data
/// splits, the three walker sets (each one set seed: scene j is drawn from
/// set seed × 1,000,003 + j, as the data's frames), the six sets above, the
/// spent diagnosis seeds and the diagnosis reserve; and the scorer's
/// fixture (`SCORE_FIXTURE_SEEDS`, not in the registration: a test's).
pub fn own_seed_ranges() -> Vec<(String, Range<u64>)> {
    let mut v: Vec<(String, Range<u64>)> = vec![
        ("M2's data splits".into(), 23_000..23_003),
        ("W-A".into(), 24_100..24_101),
        ("W-B".into(), 24_200..24_201),
        ("W-C".into(), 24_300..24_301),
    ];
    v.extend(WSet::ALL.iter().map(|w| (w.name().to_string(), w.seeds())));
    v.push(("diagnosis, spent".into(), 24_900..24_902));
    v.push(("diagnosis reserve".into(), 26_000..26_100));
    v.push(("the scorer's fixture".into(), SCORE_FIXTURE_SEEDS));
    v
}

/// Every range Part W must stay clear of, by name: Part E2's list
/// (`e2::seed_ranges`: E2's sets and smokes, Part E's sets and test set, the
/// validation episodes, the door-leaf check, the smoke base, M1's training
/// splits and the diagnosis base 14000), Part E3's two sets, and the ranges
/// the M1 test registration's F.2 adds (draft r2, sha256 14b8c062…): N-44
/// cycle 2's development sets 18000-18999, the v2 dataset's split seeds
/// 11000-11002 and row T's new set 20000-20069 (episodes::M1_TEST_SEED_BASE, M1_TEST_EPISODES).
pub fn foreign_seed_ranges() -> Vec<(String, Range<u64>)> {
    let mut v = e2::seed_ranges();
    for s in crate::e3::E3Set::ALL {
        v.push((s.name().to_string(), s.seed_base()..s.seed_base() + s.len() as u64));
    }
    v.push(("N-44 cycle 2's development sets".into(), 18_000..19_000));
    v.push(("the v2 dataset's splits".into(), 11_000..11_003));
    v.push(("row T's M1 test set".into(), crate::episodes::M1_TEST_SEED_BASE..crate::episodes::M1_TEST_SEED_BASE + crate::episodes::M1_TEST_EPISODES));
    // Part E4's sets, registered after Part W (their own test checks them against Part W's; this is the other way).
    for s in crate::e4::E4Set::ALL {
        v.push((format!("Part E4 {}", s.name()), s.seed_base()..s.seed_base() + s.len() as u64));
    }
    v
}

fn overlap(a: &Range<u64>, b: &Range<u64>) -> bool {
    a.start < b.end && b.start < a.end
}

/// Pairs of named ranges that share a seed: Part W's own among themselves,
/// and each of Part W's against every foreign range.
pub fn seed_clashes() -> Vec<String> {
    clashes(&own_seed_ranges(), &foreign_seed_ranges())
}

/// Pairs of named ranges that share a seed: `own` among themselves, and
/// each of `own` against every range of `foreign`.
pub fn clashes(own: &[(String, Range<u64>)], foreign: &[(String, Range<u64>)]) -> Vec<String> {
    let mut out = Vec::new();
    for (i, (a, ra)) in own.iter().enumerate() {
        for (b, rb) in own.iter().skip(i + 1) {
            if overlap(ra, rb) {
                out.push(format!("{a} {ra:?} and {b} {rb:?}"));
            }
        }
        for (b, rb) in foreign {
            if overlap(ra, rb) {
                out.push(format!("{a} {ra:?} and {b} {rb:?}"));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Part W's seed ranges are disjoint from each other and from every range
    /// E2, E3 and the M1 test registration's F.2 name; each set holds as many
    /// visits as the E2 set it mirrors, from its own base.
    #[test]
    fn the_part_w_seed_ranges_are_disjoint() {
        let clashes = seed_clashes();
        assert!(clashes.is_empty(), "{clashes:#?}");
        let sizes: Vec<usize> = WSet::ALL.iter().map(|w| w.len()).collect();
        assert_eq!(sizes, vec![72, 48, 48, 48, 3, 96]);
        assert_eq!(WSet::ALL.map(|w| w.seed_base()), [24_400, 24_500, 24_600, 24_700, 24_800, 25_000]);
        // The check sees a clash when there is one.
        assert!(overlap(&(24_100..24_101), &(24_000..24_200)) && !overlap(&(1..2), &(2..3)));
        // Row T's set is read from its own constants above; their values as
        // registered (F.2: seeds 20000 + k, k = 0-69) are pinned here, so a
        // change to them fails this test instead of moving the check with it.
        assert_eq!((crate::episodes::M1_TEST_SEED_BASE, crate::episodes::M1_TEST_EPISODES), (20_000, 70), "row T's set moved: check Part W's seeds against its registration again");
        assert!(foreign_seed_ranges().iter().any(|(n, r)| n == "row T's M1 test set" && *r == (20_000..20_070)));
    }

    /// The registration's seeds table (W.3, frozen at r2) names exactly these
    /// ranges, each on its own row: what is rendered is what was registered.
    #[test]
    fn the_registration_names_part_ws_seeds() {
        let doc = std::fs::read_to_string(format!("{}/../../../docs/results/perception_m2_preregistration.md", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let row = |seeds: &str, what: &str| doc.lines().any(|l| l.starts_with(&format!("| {seeds} | {what}")));
        for w in WSet::ALL {
            let r = w.seeds();
            assert!(row(&format!("{}–{}", r.start, r.end - 1), w.name()), "{}: no row for {r:?}", w.name());
        }
        for (seeds, what) in [("23000–23002", "M2's data splits"), ("24100", "W-A"), ("24200", "W-B"), ("24300", "W-C"), ("24900, 24901", "spent"), ("26000–26099", "any further diagnosis")] {
            assert!(row(seeds, what), "no row {seeds} | {what}");
        }
    }

    /// The scorer's M2 pin is the INT8 the registration's pins amendment
    /// (Amendment 3) names, character for character.
    #[test]
    fn the_m2_pin_is_the_registrations() {
        let doc = std::fs::read_to_string(format!("{}/../../../docs/results/perception_m2_preregistration.md", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let pin = M2_INT8_SHA256.expect("M2 is pinned");
        assert_eq!(pin.len(), 64);
        assert!(doc.contains("**Amendment 3, 2026-11-30, M2's pins (W.5 step 4).**"));
        assert!(doc.contains(&format!("vigilnet_int8.onnx **{pin}**")), "the registration does not name {pin}");
    }

    /// Every cache W.3.2 scores has exactly one pin, in the scorer's order
    /// (each set's conditions, W-NF's one "as scripted"), and the
    /// registration's pins amendment (Amendment 6) lists each pin as its
    /// render printed it.
    #[test]
    fn every_cache_has_its_one_pin_and_the_registration_lists_it() {
        let mut want: Vec<(String, String)> = Vec::new();
        for w in WSet::ALL {
            if w == WSet::NF {
                want.push((w.name().into(), "as scripted".into()));
            }
            for c in w.conditions() {
                want.push((w.name().into(), c.name.into()));
            }
        }
        let got: Vec<(String, String)> = W_PINS.iter().map(|p| (p.0.to_string(), p.1.to_string())).collect();
        assert_eq!(got, want);
        let doc = std::fs::read_to_string(format!("{}/../../../docs/results/perception_m2_preregistration.md", env!("CARGO_MANIFEST_DIR"))).unwrap();
        assert!(doc.contains("**Amendment 6, 2026-11-30, W.3.2's pins (W.5 step 5).**"));
        for p in W_PINS {
            assert_eq!((p.3.len(), p.4.len()), (64, 64), "{} {}", p.0, p.1);
            let line = format!("| {} | {} | {} | {} | {} |", p.0, p.1, p.2, p.3, p.4);
            assert!(doc.contains(&line), "the registration does not list {line}");
        }
    }

    /// Each set's conditions are its Part E set's, and its caches are named
    /// part_w_*, never a Part E or E2 cache's name.
    #[test]
    fn each_set_has_its_part_e_conditions_and_its_own_caches() {
        assert_eq!(WSet::NA.conditions().len(), 4);
        assert_eq!(WSet::NB.conditions().len(), 2);
        for w in [WSet::NC, WSet::ND, WSet::NE] {
            assert_eq!(w.conditions().len(), 1, "{}", w.name());
        }
        assert!(WSet::NF.conditions().is_empty());
        for w in WSet::ALL {
            for c in w.conditions() {
                let d = WSet::cache_dir_name(c);
                assert!(d.starts_with("part_w_") && d != c.dir_name() && d != e2::cache_dir_name(c, false), "{d}");
            }
            assert_eq!(WSet::named(w.name()), Some(w));
        }
    }

    /// A Part W set drawn as Part W draws it keeps its own name, ids, seeds
    /// and caches, so the scorer built on `Drawn` reads the caches Part W
    /// rendered and pinned; its conditions come in the pins' order.
    #[test]
    fn part_ws_sets_drawn_keep_their_names_seeds_and_caches() {
        for w in WSet::ALL {
            let d = w.drawn();
            assert_eq!((d.script, d.name, d.tag, d.seed_base, d.len(), d.seeds()), (w, w.name(), w.tag(), w.seed_base(), w.len(), w.seeds()));
            for c in w.conditions() {
                assert_eq!(d.cache_dir_name(c), WSet::cache_dir_name(c));
            }
        }
        assert_eq!(WSet::NF.drawn().nf_dir(), WSet::NF_DIR);
        let order: Vec<(String, String)> = WSet::ALL.iter().flat_map(|w| w.drawn().condition_names().into_iter().map(move |c| (w.name().to_string(), c.to_string()))).collect();
        let pinned: Vec<(String, String)> = W_PINS.iter().map(|p| (p.0.to_string(), p.1.to_string())).collect();
        assert_eq!(order, pinned, "the pins' order");
    }

    /// A pin is found by part, set and condition, once; none or two is refused, naming the part.
    #[test]
    fn a_pin_is_found_once_and_none_or_two_is_refused() {
        let pins = pins();
        assert_eq!(pin_of(&pins, "Part W", "W-NC", "as scripted").unwrap().frames, 70000);
        assert_eq!(pin_of(&pins, "RV", "R-NC", "as scripted").unwrap_err(), "RV pins nothing for R-NC as scripted: no pin, no scoring");
        let twice = [pins[0].clone(), pins[0].clone()];
        assert!(pin_of(&twice, "Part W", "W-NA", "no leaf").unwrap_err().contains("twice"));
    }

    /// The clash check sees a range shared within `own` and one shared with `foreign`, by name.
    #[test]
    fn the_clash_check_names_both_ranges_of_each_clash() {
        let own = vec![("a".to_string(), 0..10), ("b".to_string(), 9..12)];
        let foreign = vec![("c".to_string(), 11..20), ("d".to_string(), 20..30)];
        assert_eq!(clashes(&own, &foreign), ["a 0..10 and b 9..12", "b 9..12 and c 11..20"]);
        assert!(clashes(&own[..1], &foreign[1..]).is_empty());
    }

    /// The scorer's fixture draws on seeds no part has registered: each of
    /// its six sets lies inside `SCORE_FIXTURE_SEEDS`, apart from the others,
    /// and the range clears every range Part W's, REALVIDEO's, Part E5's and
    /// C2's code names (their sets and every list each checks against). The
    /// renders' camera seeds (seed base × 20 + k) are then clear too. Listed
    /// with Part W's own seeds, it is in each later part's list.
    #[test]
    fn the_score_fixtures_seeds_are_clear_of_every_registered_range() {
        let fixture = [("the scorer's fixture".to_string(), SCORE_FIXTURE_SEEDS)];
        let is_fixture = |(n, r): &(String, Range<u64>)| n.ends_with("the scorer's fixture") && *r == SCORE_FIXTURE_SEEDS;
        assert!(own_seed_ranges().contains(&fixture[0]), "listed with Part W's own, for every later check");
        for (part, list) in [("REALVIDEO", crate::rv::foreign_seed_ranges()), ("Part E5", crate::e5::seed_ranges()), ("C2", crate::c2::seed_ranges())] {
            assert!(list.iter().any(is_fixture), "{part}'s list keeps clear of the fixture");
        }
        let mut registered: Vec<(String, Range<u64>)> = own_seed_ranges();
        registered.extend(foreign_seed_ranges());
        registered.extend(crate::rv::own_seed_ranges());
        registered.extend(crate::rv::foreign_seed_ranges());
        registered.extend(crate::c2::seed_ranges());
        registered.push((crate::c2::C2_NAME.to_string(), crate::c2::seeds()));
        registered.push(("C2's diagnosis reserve".into(), crate::c2::C2_DIAGNOSIS_SEEDS));
        registered.retain(|r| !is_fixture(r));
        for name in ["W-NF", "REALVIDEO R-T", "R-NF", "Part E5 E-M", "C2-F", "row T's M1 test set"] {
            assert!(registered.iter().any(|(n, _)| n == name), "{name} is among them");
        }
        let found = clashes(&fixture, &registered);
        assert!(found.is_empty(), "{found:#?}");
        let sets: Vec<(String, Range<u64>)> = WSet::ALL.iter().map(|w| (w.name().to_string(), score_fixture_base(*w)..score_fixture_base(*w) + w.len() as u64)).collect();
        assert!(clashes(&sets, &[]).is_empty(), "{sets:?}");
        for (name, r) in &sets {
            assert!(SCORE_FIXTURE_SEEDS.start <= r.start && r.end <= SCORE_FIXTURE_SEEDS.end, "{name} {r:?}");
        }
        assert_eq!(WSet::ALL.map(score_fixture_base), [29_000, 29_100, 29_200, 29_300, 29_400, 29_500]);
        // The check sees a clash when there is one: the fixture on W-NA's seeds.
        assert!(!clashes(&[("x".to_string(), 24_400..24_401)], &registered).is_empty());
    }
}
