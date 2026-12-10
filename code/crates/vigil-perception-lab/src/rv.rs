//! The real-video plan's simulated sets on fresh seeds
//! (docs/results/perception_realvideo_preregistration.md RV.2.3), built as
//! `e4` builds E-I to E-L: earlier parts' builders, scripts and scorers
//! unchanged, RV's seed bases, each set's cache under its own name.
//! - R-NA to R-NF draw Part W's W-NA to W-NF scripts (`wsets::Drawn`: E2's
//!   builders), in caches named part_rv_*. `vigil_perception_eval
//!   --rv-render`, `--rv-check` and `--rv-score` render, check and score them.
//! - R-A to R-C draw Part W's walker sets W-A to W-C from RV's set seeds,
//!   only if a comparator is M2. Part W's `vigil_walker_poses --render` and
//!   `--score` render and score them.
//! - R-T is row T's set on RV's base. Row T's own command renders and
//!   scores it.
//! - D3's splits and RV's diagnosis seeds are named here, so the seed test
//!   checks them with the rest.
//!
//! Nothing here is scored until the sets are rendered and pinned (`RV_PINS`
//! and `RV_WALKER_PINS`, empty until RV.6 step 11).

use crate::leaf_retrain::Pin;
use crate::wsets::{self, Drawn, WSet};
use std::ops::Range;

/// R-NA to R-NF.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RvSet {
    NA,
    NB,
    NC,
    ND,
    NE,
    NF,
}

/// RV's caches' prefix, in place of Part E's "part_e_" (R-NF's one cache: part_rv_nf).
pub const CACHE_PREFIX: &str = "part_rv_";

impl RvSet {
    pub const ALL: [RvSet; 6] = [RvSet::NA, RvSet::NB, RvSet::NC, RvSet::ND, RvSet::NE, RvSet::NF];

    pub fn name(self) -> &'static str {
        match self {
            RvSet::NA => "R-NA",
            RvSet::NB => "R-NB",
            RvSet::NC => "R-NC",
            RvSet::ND => "R-ND",
            RvSet::NE => "R-NE",
            RvSet::NF => "R-NF",
        }
    }

    pub fn named(s: &str) -> Option<RvSet> {
        RvSet::ALL.into_iter().find(|r| r.name() == s)
    }

    /// The prefix of its episodes' and visits' ids.
    pub fn tag(self) -> &'static str {
        match self {
            RvSet::NA => "rna",
            RvSet::NB => "rnb",
            RvSet::NC => "rnc",
            RvSet::ND => "rnd",
            RvSet::NE => "rne",
            RvSet::NF => "rnf",
        }
    }

    /// The Part W set whose script it draws (RV.2.3's table: R-NA is W-NA's, and so on to R-NF, W-NF's).
    pub fn script(self) -> WSet {
        match self {
            RvSet::NA => WSet::NA,
            RvSet::NB => WSet::NB,
            RvSet::NC => WSet::NC,
            RvSet::ND => WSet::ND,
            RvSet::NE => WSet::NE,
            RvSet::NF => WSet::NF,
        }
    }

    /// Episode or visit k is seeded `seed_base() + k` (RV.2.3's table).
    pub fn seed_base(self) -> u64 {
        match self {
            RvSet::NA => 27_100,
            RvSet::NB => 27_200,
            RvSet::NC => 27_300,
            RvSet::ND => 27_400,
            RvSet::NE => 27_500,
            RvSet::NF => 27_600,
        }
    }

    /// As many episodes or visits as the Part W set it draws.
    pub fn len(self) -> usize {
        self.script().len()
    }

    pub fn seeds(self) -> Range<u64> {
        self.drawn().seeds()
    }

    /// The set as RV draws it: Part W's script on RV's seeds, ids and caches.
    pub fn drawn(self) -> Drawn {
        Drawn { script: self.script(), part: "RV", name: self.name(), tag: self.tag(), seed_base: self.seed_base(), prefix: CACHE_PREFIX }
    }

    /// Its caches' directory names under --data, in the scorer's order.
    pub fn cache_dir_names(self) -> Vec<String> {
        let d = self.drawn();
        if self.script() == WSet::NF {
            return vec![d.nf_dir()];
        }
        d.conditions().into_iter().map(|c| d.cache_dir_name(c)).collect()
    }
}

/// R-A to R-C: Part W's walker sets W-A to W-C drawn from RV's set seeds,
/// only if a comparator is M2 (RV.2.3). Scene j of a set is drawn from
/// ChaCha8Rng seeded seed × 1,000,003 + j (`vigil_walker_poses --render`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RvWalkerSet {
    A,
    B,
    C,
}

impl RvWalkerSet {
    pub const ALL: [RvWalkerSet; 3] = [RvWalkerSet::A, RvWalkerSet::B, RvWalkerSet::C];

    pub fn name(self) -> &'static str {
        match self {
            RvWalkerSet::A => "R-A",
            RvWalkerSet::B => "R-B",
            RvWalkerSet::C => "R-C",
        }
    }

    pub fn named(s: &str) -> Option<RvWalkerSet> {
        RvWalkerSet::ALL.into_iter().find(|r| r.name() == s)
    }

    /// The Part W walker set it draws.
    pub fn mirrors(self) -> &'static str {
        match self {
            RvWalkerSet::A => "W-A",
            RvWalkerSet::B => "W-B",
            RvWalkerSet::C => "W-C",
        }
    }

    /// Its one set seed (RV.2.3's table).
    pub fn seed(self) -> u64 {
        match self {
            RvWalkerSet::A => 27_700,
            RvWalkerSet::B => 27_800,
            RvWalkerSet::C => 27_900,
        }
    }

    /// `vigil_walker_poses --render`'s arguments for its Part W set, seeded
    /// `seed`: Part W's as its registration's walker-sets table records them
    /// (docs/results/perception_m2_preregistration.md).
    pub fn render_args(self, seed: u64) -> String {
        match self {
            RvWalkerSet::A => format!("--render rest --scenes 40 --repeat 5 --seed {seed} --variation nominal"),
            RvWalkerSet::B => format!("--render random --scenes 400 --repeat 5 --seed {seed} --variation nominal"),
            RvWalkerSet::C => format!("--render sweep --scenes 4 --repeat 2 --seed {seed} --sweep-deg 5 --variation nominal"),
        }
    }

    /// Its render, RV's seed, into DIR `out`.
    pub fn command(self, out: &str) -> String {
        format!("vigil_walker_poses {} --out {out}", self.render_args(self.seed()))
    }
}

/// R-T: row T's set (the M1 test registration's F.2: kinds v2, held-out v2,
/// tracked bodies), episode k seeded `RT_SEED_BASE` + k, k < `RT_EPISODES`.
pub const RT_SEED_BASE: u64 = 28_100;
pub const RT_EPISODES: u64 = crate::episodes::M1_TEST_EPISODES;

/// R-T's render: row T's own command with `--prepare-episodes`, D the data directory (RV.2.3).
pub fn rt_command(data: &str) -> String {
    format!("vigil_perception_eval --kinds v2 --test-layout v2 --episodes {RT_EPISODES} --test-seed-base {RT_SEED_BASE} --data {data} --prepare-episodes")
}

/// D3, M3's data (RV.1.5), is drawn with `vigil_perception_data --seed 27`:
/// its train, val and test splits are seeded 27000 to 27002 (split seed =
/// seed × 1000 + split index, vigil_perception_data).
pub const D3_DATA_SEED: u64 = 27;

pub fn d3_split_seeds() -> Range<u64> {
    D3_DATA_SEED * 1000..D3_DATA_SEED * 1000 + 3
}

/// D3's render with M1 as the base, RV.1.5's command (M2 as the base adds `--walker v2`).
pub fn d3_command(out: &str) -> String {
    format!("vigil_perception_data --out {out} --scatter 0.5 --test-layout v2 --classes v2 --seed {D3_DATA_SEED} --door-random 0.3333333333333333 --install rv1")
}

/// RV.6 step 7's sim installation probe, diagnosis only (its split seed 28001 inside).
pub const DIAGNOSIS_STEP7: Range<u64> = 28_000..28_050;
/// The dock-ghost diagnosis (S-1), whenever it runs: `--noise-seed-base 28050`, apartment n seeded 28050 + n − 1.
pub const DIAGNOSIS_DOCK_GHOST: Range<u64> = 28_050..28_058;

/// Part E5's four sets, by name, as its module has them (`e5::E5Set`).
pub fn e5_seed_ranges() -> Vec<(String, Range<u64>)> {
    crate::e5::E5Set::ALL.iter().map(|s| (format!("Part E5 {}", s.name()), s.seed_base()..s.seed_base() + s.len() as u64)).collect()
}

/// Where a set this tool does not render is rendered, by its name; None for
/// R-NA to R-NF (`--rv-render`) and for any other name.
pub fn rendered_elsewhere(name: &str) -> Option<String> {
    if let Some(w) = RvWalkerSet::named(name) {
        return Some(format!("{name} is Part W's {} on seed {}, only if a comparator is M2: `{}` renders it, `vigil_walker_poses --score` scores it (RV.2.3)", w.mirrors(), w.seed(), w.command("DIR")));
    }
    match name {
        "R-T" => Some(format!("R-T is row T's set: `{}` renders it, and row T's command with `--test-seed-base {RT_SEED_BASE}` scores it (RV.2.3, S-2)", rt_command("D"))),
        "D3" => Some(format!("D3 is M3's data: `{}` renders it, adding `--walker v2` with M2 as the base (RV.1.5)", d3_command("D3"))),
        _ => None,
    }
}

/// RV's own seed ranges, by name: D3's splits, R-NA to R-NF, R-A to R-C
/// (one set seed each), the two diagnosis ranges, and R-T.
pub fn own_seed_ranges() -> Vec<(String, Range<u64>)> {
    let mut v: Vec<(String, Range<u64>)> = vec![("D3's splits".into(), d3_split_seeds())];
    v.extend(RvSet::ALL.iter().map(|s| (s.name().to_string(), s.seeds())));
    v.extend(RvWalkerSet::ALL.iter().map(|s| (s.name().to_string(), s.seed()..s.seed() + 1)));
    v.push(("RV.6 step 7's diagnosis".into(), DIAGNOSIS_STEP7));
    v.push(("the dock-ghost diagnosis".into(), DIAGNOSIS_DOCK_GHOST));
    v.push(("R-T".into(), RT_SEED_BASE..RT_SEED_BASE + RT_EPISODES));
    v
}

/// Every range RV must stay clear of, by name: `e4::seed_ranges` (E2's list,
/// E3's, N-44 cycle 2's, the datasets', row T's and Part W's as its
/// registration had them), E4's sets, Part W's own ranges as its code holds
/// them (`wsets::own_seed_ranges`), E5's sets, and the C2 development set
/// with its diagnosis reserve (`c2`).
pub fn foreign_seed_ranges() -> Vec<(String, Range<u64>)> {
    let mut v = crate::e4::seed_ranges();
    v.extend(crate::e4::E4Set::ALL.iter().map(|s| (format!("Part E4 {}", s.name()), s.seed_base()..s.seed_base() + s.len() as u64)));
    v.extend(wsets::own_seed_ranges().into_iter().map(|(n, r)| (format!("Part W (wsets) {n}"), r)));
    v.extend(e5_seed_ranges());
    v.push((crate::c2::C2_NAME.to_string(), crate::c2::seeds()));
    v.push((format!("{}'s diagnosis reserve", crate::c2::C2_NAME), crate::c2::C2_DIAGNOSIS_SEEDS));
    v
}

/// RV's pins for R-NA to R-NF: (set, condition, frames, frames.u8 sha256,
/// scripts.tsv sha256), each line its check's (`--rv-check`), landed by the
/// pins row at RV.6 step 11 before any model runs on the set. Empty until
/// then: the scorer refuses every set.
pub const RV_PINS: &[(&str, &str, usize, &str, &str)] = &[];

/// RV's pins for R-A to R-C: (set, images.u8, seg.u8, meta.jsonl sha256),
/// as Part W's note pins W-A to W-C (RV.2.3). Empty until RV.6 step 11.
pub const RV_WALKER_PINS: &[(&str, &str, &str, &str)] = &[];

pub fn pins() -> Vec<Pin> {
    RV_PINS.iter().map(|r| Pin { set: r.0.into(), condition: r.1.into(), frames: r.2, sha256: r.3.into(), scripts_sha256: r.4.into() }).collect()
}

/// The one pin of (`set`, condition): refused if there is none, or two.
pub fn pin_for<'p>(pins: &'p [Pin], set: RvSet, cond: &str) -> Result<&'p Pin, String> {
    wsets::pin_of(pins, "RV", set.name(), cond)
}

/// The one pin of a walker set: refused if there is none, or two.
pub fn walker_pin_for(set: RvWalkerSet) -> Result<(&'static str, &'static str, &'static str), String> {
    let mut hit = RV_WALKER_PINS.iter().filter(|p| p.0 == set.name());
    match (hit.next(), hit.next()) {
        (Some(p), None) => Ok((p.1, p.2, p.3)),
        (None, _) => Err(format!("RV pins nothing for {}: no pin, no scoring", set.name())),
        _ => Err(format!("RV pins {} twice", set.name())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn registration() -> String {
        std::fs::read_to_string(format!("{}/../../../docs/results/perception_realvideo_preregistration.md", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }

    /// RV's ranges are disjoint from each other and from every range of
    /// `foreign_seed_ranges`, each checked by name; row T, Part W's W-NF (as
    /// registered and as its code holds it), E-I, E-M and C2-F with its
    /// reserve are among them, and RV's diagnosis seeds are two named ranges
    /// checked like the rest.
    #[test]
    fn the_realvideo_seed_ranges_are_disjoint() {
        let (own, foreign) = (own_seed_ranges(), foreign_seed_ranges());
        let clashes = wsets::clashes(&own, &foreign);
        assert!(clashes.is_empty(), "{clashes:#?}");
        for name in ["row T", "Part W: W-NF", "Part W (wsets) W-NF", "Part E4 E-I", "Part E5 E-M", "C2-F", "C2-F's diagnosis reserve"] {
            assert!(foreign.iter().any(|(n, _)| n == name), "{name} is among them");
        }
        let names: HashSet<&str> = own.iter().chain(&foreign).map(|(n, _)| n.as_str()).collect();
        assert_eq!(names.len(), own.len() + foreign.len(), "every range has its own name");
        for (name, r) in [("RV.6 step 7's diagnosis", 28_000..28_050), ("the dock-ghost diagnosis", 28_050..28_058)] {
            assert!(own.contains(&(name.to_string(), r)), "{name}");
        }
        // The values as registered, so a change to them fails here instead of moving the check with them.
        assert_eq!(RvSet::ALL.map(|s| s.seed_base()), [27_100, 27_200, 27_300, 27_400, 27_500, 27_600]);
        assert_eq!(RvSet::ALL.map(|s| s.len()), [72, 48, 48, 48, 3, 96]);
        assert_eq!(RvWalkerSet::ALL.map(|s| s.seed()), [27_700, 27_800, 27_900]);
        assert_eq!((d3_split_seeds(), RT_SEED_BASE, RT_EPISODES), (27_000..27_003, 28_100, 70));
        // The check sees a clash when there is one: R-NF on Part W's W-NF's seeds.
        assert!(!wsets::clashes(&[("R-NF".to_string(), 25_000..25_096)], &foreign).is_empty());
    }

    /// RV.2.3's seeds table names each of RV's ranges on its own row, and
    /// its disjointness list names E5's four ranges as `e5::E5Set` has them:
    /// what is rendered is what was registered.
    #[test]
    fn the_registration_names_rvs_seeds() {
        let doc = registration();
        let row = |seeds: &str, set: &str| doc.lines().any(|l| l.starts_with(&format!("| {seeds} | {set} |")));
        for s in RvSet::ALL {
            assert!(row(&format!("{} + k, k < {}", s.seed_base(), s.len()), s.name()), "{}", s.name());
        }
        for w in RvWalkerSet::ALL {
            assert!(row(&w.seed().to_string(), w.name()), "{}", w.name());
        }
        assert!(row("27000–27002", "D3") && row(&format!("{RT_SEED_BASE} + k, k < {RT_EPISODES}"), "R-T"));
        assert!(doc.contains("28000–28049 RV.6 step 7; 28050–28057 the dock-ghost diagnosis (S-1)"));
        for s in crate::e5::E5Set::ALL {
            let r = s.seed_base()..s.seed_base() + s.len() as u64;
            assert!(doc.contains(&format!("{} {}–{}", s.name(), r.start, r.end - 1)), "{}", s.name());
        }
    }

    /// Part E5 keeps clear of RV's sets by a list of its own
    /// (`e5::seed_ranges`, its "REALVIDEO" lines): every one of RV's ranges
    /// lies inside one of them, so E5's check covers every seed RV draws.
    #[test]
    fn part_e5s_list_covers_every_realvideo_range() {
        let e5: Vec<Range<u64>> = crate::e5::seed_ranges().into_iter().filter(|(n, _)| n.starts_with("REALVIDEO ")).map(|(_, r)| r).collect();
        for (name, r) in own_seed_ranges() {
            assert!(e5.iter().any(|e| e.start <= r.start && r.end <= e.end), "{name} {r:?} is outside Part E5's REALVIDEO list");
        }
    }

    /// Each of R-NA to R-NF draws its Part W set's script, size and
    /// conditions on RV's own seeds, ids and caches.
    #[test]
    fn each_set_draws_its_part_w_script_on_rvs_own_seeds() {
        for s in RvSet::ALL {
            let (d, w) = (s.drawn(), s.script().drawn());
            assert_eq!((d.script, d.len(), d.conditions(), d.condition_names()), (w.script, w.len(), w.conditions(), w.condition_names()));
            assert_ne!((d.seed_base, d.tag, d.prefix), (w.seed_base, w.tag, w.prefix));
            assert_eq!((d.part, RvSet::named(s.name())), ("RV", Some(s)));
        }
        assert_eq!(RvSet::NA.cache_dir_names(), ["part_rv_ea_no_leaf", "part_rv_ea_closed", "part_rv_ea_ajar", "part_rv_ea_open"]);
        assert_eq!(RvSet::NF.cache_dir_names(), ["part_rv_nf"]);
    }

    /// No RV cache takes an earlier part's cache's name (the door-leaf
    /// check's, Part E's and its smokes', E2's, E-F's, E3's, E4's, Part W's,
    /// the episode scorer's), nor another RV cache's.
    #[test]
    fn no_rv_cache_has_an_earlier_caches_name() {
        let mut earlier: HashSet<String> = HashSet::new();
        for c in &crate::door_leaf::CONDITIONS {
            earlier.insert(c.dir_name());
        }
        for c in &crate::leaf_retrain::CONDITIONS {
            for smoke in [false, true] {
                earlier.insert(crate::e2::cache_dir_name(c, smoke));
            }
            earlier.insert(c.dir_name());
            earlier.insert(c.smoke_dir_name());
        }
        for smoke in [false, true] {
            earlier.insert(crate::e2::ef_dir_name(smoke).into());
        }
        earlier.extend(crate::e3::E3Set::ALL.iter().map(|s| s.dir_name().to_string()));
        earlier.extend(crate::e4::E4Set::ALL.iter().map(|s| s.dir_name().to_string()));
        for w in WSet::ALL {
            earlier.extend(w.conditions().into_iter().map(WSet::cache_dir_name));
        }
        earlier.extend([WSet::NF_DIR, "episodes_test", "episodes_val"].map(String::from));
        let ours: Vec<String> = RvSet::ALL.iter().flat_map(|s| s.cache_dir_names()).collect();
        assert_eq!((ours.len(), ours.iter().collect::<HashSet<_>>().len()), (10, 10), "ten caches, each its own name");
        for d in &ours {
            assert!(d.starts_with(CACHE_PREFIX) && !earlier.contains(d), "{d}");
        }
    }

    /// The pins are empty until RV.6 step 11, so every set is refused: a
    /// set without its pin is refused, and a pin is found once, twice refused.
    #[test]
    fn a_set_without_its_pin_is_refused() {
        assert!(RV_PINS.is_empty() && RV_WALKER_PINS.is_empty());
        let pins = pins();
        for s in RvSet::ALL {
            for c in s.drawn().condition_names() {
                assert_eq!(pin_for(&pins, s, c).unwrap_err(), format!("RV pins nothing for {} {c}: no pin, no scoring", s.name()));
            }
        }
        for w in RvWalkerSet::ALL {
            assert!(walker_pin_for(w).unwrap_err().contains("RV pins nothing"), "{}", w.name());
        }
        let one = Pin { set: "R-NC".into(), condition: "as scripted".into(), frames: 1, sha256: "a".repeat(64), scripts_sha256: "b".repeat(64) };
        assert_eq!(pin_for(std::slice::from_ref(&one), RvSet::NC, "as scripted"), Ok(&one));
        assert!(pin_for(&[one.clone(), one], RvSet::NC, "as scripted").unwrap_err().contains("twice"));
    }

    /// R-A to R-C are Part W's walker renders, argument for argument, but
    /// for the seed: with Part W's seeds they are its registration's commands.
    #[test]
    fn the_walker_sets_are_part_ws_renders_on_rvs_seeds() {
        let doc = std::fs::read_to_string(format!("{}/../../../docs/results/perception_m2_preregistration.md", env!("CARGO_MANIFEST_DIR"))).unwrap();
        for (w, part_w_seed) in RvWalkerSet::ALL.into_iter().zip([24_100, 24_200, 24_300]) {
            let registered = format!("| {} | `{}` |", w.mirrors(), w.render_args(part_w_seed));
            assert!(doc.contains(&registered), "the registration does not list {registered}");
            assert_eq!(w.render_args(w.seed()), w.render_args(part_w_seed).replace(&part_w_seed.to_string(), &w.seed().to_string()));
        }
        assert_eq!(RvWalkerSet::C.command("D"), "vigil_walker_poses --render sweep --scenes 4 --repeat 2 --seed 27900 --sweep-deg 5 --variation nominal --out D");
    }

    /// A set rendered by another tool names that tool's command; R-NA to
    /// R-NF and unknown names name none.
    #[test]
    fn a_set_rendered_elsewhere_names_its_tool() {
        assert!(rendered_elsewhere("R-T").unwrap().contains("--test-seed-base 28100 --data D --prepare-episodes"));
        assert!(rendered_elsewhere("R-B").unwrap().contains("--render random --scenes 400 --repeat 5 --seed 27800"));
        assert!(rendered_elsewhere("D3").unwrap().contains(&d3_command("D3")));
        assert_eq!((rendered_elsewhere("R-NA"), rendered_elsewhere("R-X")), (None, None));
    }

    /// D3's command is RV.1.5's, word for word, and the one the data tool's
    /// header gives.
    #[test]
    fn d3s_command_is_the_registrations() {
        let words = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(words(&registration()).contains(&format!("`{}`", d3_command("D3"))));
        let header = std::fs::read_to_string(format!("{}/src/bin/vigil_perception_data.rs", env!("CARGO_MANIFEST_DIR"))).unwrap();
        assert!(header.lines().any(|l| l.trim_start_matches("//!").trim() == d3_command("D3")));
    }
}
