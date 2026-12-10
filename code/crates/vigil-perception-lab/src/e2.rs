//! Part E2 (docs/results/perception_part_e2_preregistration.md): the sets on
//! their own disjoint seeds, E-F (long stays with a carer), E-F's long-stay
//! outcome per visit, and bar (2)'s mechanism classifier. Nothing here is
//! scored until the registration is frozen; the scorer
//! (`vigil_perception_eval --part-e2-score`) reads the bars Part E's
//! registration states (`leaf_retrain::REGISTRATION`) and the E-F bars held
//! here, never the E2 document.

use crate::door_leaf;
use crate::episodes::{Companion, Episode, Transitions, VisitScript, VISIT_STAY_S};
use crate::leaf_retrain::{self, Set, EC_CARER, EC_STAY_S};
use crate::stage::Lab;

/// Part E2's sets: Part E's E-A to E-E scripts on new seeds, and E-F.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum E2Set {
    A,
    B,
    C,
    D,
    E,
    F,
}

impl E2Set {
    pub const ALL: [E2Set; 6] = [E2Set::A, E2Set::B, E2Set::C, E2Set::D, E2Set::E, E2Set::F];

    pub fn name(self) -> &'static str {
        match self {
            E2Set::A => "E2-A",
            E2Set::B => "E2-B",
            E2Set::C => "E2-C",
            E2Set::D => "E2-D",
            E2Set::E => "E2-E",
            E2Set::F => "E-F",
        }
    }

    pub fn tag(self) -> &'static str {
        match self {
            E2Set::A => "e2a",
            E2Set::B => "e2b",
            E2Set::C => "e2c",
            E2Set::D => "e2d",
            E2Set::E => "e2e",
            E2Set::F => "ef",
        }
    }

    /// Episode or visit k is seeded `seed_base() + k` (registered), or
    /// `E2_SMOKE_SEED_BASE + offset + k` on the builder-commit smoke.
    pub fn seed_base(self) -> u64 {
        match self {
            E2Set::A => 16_000,
            E2Set::B => 16_100,
            E2Set::C => 16_200,
            E2Set::D => 16_300,
            E2Set::E => 16_400,
            E2Set::F => 16_500,
        }
    }

    /// How many episodes or visits it holds: Part E's sizes (E.3), and E-F's 96
    /// (8 residents x `EF_SEEDS` seeds x 2 arrangements).
    pub fn len(self) -> usize {
        match self {
            E2Set::F => crate::sampler::RESIDENT_IDS as usize * EF_SEEDS as usize * 2,
            s => s.part_e().expect("E2-A to E2-E are Part E's").len(),
        }
    }

    /// The Part E set whose script it reuses (E-F: none, its own).
    pub fn part_e(self) -> Option<Set> {
        match self {
            E2Set::A => Some(Set::EA),
            E2Set::B => Some(Set::EB),
            E2Set::C => Some(Set::EC),
            E2Set::D => Some(Set::ED),
            E2Set::E => Some(Set::EE),
            E2Set::F => None,
        }
    }
}

/// The builder-commit smoke's seeds: `E2_SMOKE_SEED_BASE + 100 x set index + k`
/// (set index in `E2Set::ALL` order), each set below `E2_SMOKE_STRIDE` episodes.
pub const E2_SMOKE_SEED_BASE: u64 = 17_000;
pub const E2_SMOKE_STRIDE: u64 = 100;

/// E-F: a long stay (E-E's 1,260 s lengthened so that a long-stay alarm late
/// by more than `EF_LATE_AFTER_S` is still inside the stay: the deadline +
/// 180 s), with E-C's carer arriving 60 s before the deadline (E-C's lead
/// before its exit), 0-1.0 m from the bathroom door zone.
pub const EF_STAY_S: f32 = 1_380.0;
pub const EF_CARER: Companion = Companion { arrive_s: 1_140.0, ..EC_CARER };
pub const EF_SEEDS: u64 = 6;

/// The visits of `set` (E2-B to E-F; E2-A is episodes, built by the eval's
/// `episodes_of`), visit k seeded `base` + k, ids `tag` + k.
pub fn visits(lab: &Lab, set: E2Set, base: u64) -> Result<Vec<Episode>, String> {
    let tag = set.tag();
    let id = |k: u64| (base + k, format!("{tag}{k:02}"));
    match set {
        E2Set::B => door_leaf::visits_seeded(lab, id, |_| VisitScript::PART_B),
        E2Set::C => door_leaf::visits_seeded(lab, id, |_| VisitScript { stay_s: EC_STAY_S, companion: Some(EC_CARER), transitions: Transitions::Snapped }),
        E2Set::D => door_leaf::visits_seeded(lab, id, |k| VisitScript { stay_s: VISIT_STAY_S, companion: Some(leaf_retrain::ed_companion(k)), transitions: Transitions::Snapped }),
        E2Set::E => leaf_retrain::long_stays(lab, base, tag),
        E2Set::F => door_leaf::visits_seeded_n(lab, EF_SEEDS, id, |_| VisitScript { stay_s: EF_STAY_S, companion: Some(EF_CARER), transitions: Transitions::Snapped }),
        E2Set::A => Err("E2-A is a set of episodes, not visits".into()),
    }
}

/// Part E2's cache directory under --data for one of Part E's conditions:
/// Part E's name with "part_e2_" for "part_e_" (a smoke run's: smoke_ before
/// it), so no Part E2 cache ever has a Part E cache's name.
pub fn cache_dir_name(c: &leaf_retrain::Condition, smoke: bool) -> String {
    let name = c.dir_name().replacen("part_e_", "part_e2_", 1);
    if smoke {
        format!("smoke_{name}")
    } else {
        name
    }
}

/// E-F's cache directory under --data (a smoke run's: smoke_ before it).
pub fn ef_dir_name(smoke: bool) -> &'static str {
    if smoke {
        "smoke_part_e2_ef"
    } else {
        "part_e2_ef"
    }
}

/// Part E2's pins: every registered cache's frames and the sha256 of its
/// frames.u8 and scripts.tsv, as (set, condition, frames, frames sha256,
/// scripts sha256), set and condition named as Part E's (`leaf_retrain::Pin`;
/// E-F as "E-F", "as scripted"). The scorer refuses every cache without its
/// pin, and every cache that differs from it. E2-A to E2-E's nine are the pins
/// row's (E2.8 step 5): the registered render printed them, from a clean
/// checkout of the tool row's commit 7aee1e6f, and they were checked against
/// the files with sha256sum. The registration's pins table (E2.10) holds the
/// same rows. E-F's line is its own row's (step 8, as the registration's E2.12
/// has it): the registered render printed it, from a clean worktree of
/// be4055ce (the commit that landed E2.12), before phase C's data step, and it
/// was checked against the files with sha256sum.
pub const E2_PINS: &[(&str, &str, usize, &str, &str)] = &[
    ("E-A", "no leaf", 18627, "13a7120b275198fd14005f1954cfd9262fbda90667f92ed10328ade693c3bafa", "2d5258300c3811cdb4aa65ce984a8aa2a6a1468c862d9fda24e7410d69033865"),
    ("E-A", "closed", 18627, "eb1b5aa320351f7e0f91d1a94ed141416c3e39968da12a53cf40a9338bbccdf5", "2eb4c04418d73134a01222c61f71296b2dfea4a25792967fd41f4768b68caa63"),
    ("E-A", "ajar", 18627, "4b22725d0560d89478ec8fba5ff408627f1ba8c75e7740e0ece71e309425f7a2", "145392e1f32703a5d8ff11e742ad4b5c4e0624aac39ffd28a6b11d82fa5bd607"),
    ("E-A", "open", 18627, "a985adc27634f52d39edf2f179f8f730e84d328a9aa595ea28f1073f17859f9a", "0e548ca81945d8dfdd538e2f3bee98b65ecf0244cd0e72f6c1ceecea338152a7"),
    ("E-B", "no leaf", 41241, "55920990fb2ac6048ad45dbe5353fd1b1989cf0e26a61e89fa91a08c2d7b9043", "bf35ae1027cbab6e81c3f32e85e966ab090ca9a5f35947e43285d073eecbdb1a"),
    ("E-B", "as scripted", 41241, "a8f26430507c0565837544086d4483ffab827ca8d381ee2ec99a78202be30ec3", "4cef2190266cf4972fbbf6018fbd8eeb5de4f2e0f1052c94b9454c0a63f657d4"),
    ("E-C", "as scripted", 70212, "8285a0846e970e68110dd46b04c02e2ec335e5ed4069ad8568c8509b74f881d1", "5e1760291fa032f8002f620148b88a9a2a915022e0277e19a2527f1fc34b3ce4"),
    ("E-D", "as scripted", 41411, "923604324f4f7519735e1abbf85a52f97da91a205911ebae479a39679ce3515b", "defc5b553211fd59627bf1342fb6f071b0e7a037953f7b198af63bc526ae53e8"),
    ("E-E", "as scripted", 19683, "f0ea018a71faa8d7c94008db9a4c111d3a1bed34be0c732a9042ab800993634d", "1488d40a2616081fa26610f552744d32fd580455495b677d86d5651691b24362"),
    ("E-F", "as scripted", 687421, "289af967a58d9eb02affeb22847e14aee9dbcaa47b0e78cb7aa52b697531a07d", "921c9591f6b5815bff0f05e69f4266e2fdcc55b53fdb5473f0bb2c6154da1251"),
];

pub fn pins() -> Vec<leaf_retrain::Pin> {
    pins_of(E2_PINS)
}

fn pins_of(rows: &[(&str, &str, usize, &str, &str)]) -> Vec<leaf_retrain::Pin> {
    rows.iter()
        .map(|r| leaf_retrain::Pin { set: r.0.into(), condition: r.1.into(), frames: r.2, sha256: r.3.into(), scripts_sha256: r.4.into() })
        .collect()
}

/// The one pin of (`set`, `condition`): refused if there is none, or two.
pub fn pin_for<'a>(pins: &'a [leaf_retrain::Pin], set: &str, condition: &str) -> Result<&'a leaf_retrain::Pin, String> {
    let mut hit = pins.iter().filter(|p| p.set == set && p.condition == condition);
    match (hit.next(), hit.next()) {
        (Some(p), None) => Ok(p),
        (None, _) => Err(format!("Part E2 pins nothing for {set} '{condition}': no pin, no scoring")),
        _ => Err(format!("Part E2 pins {set} '{condition}' twice")),
    }
}

/// A cache against its pin: its frame count, frames.u8 sha256 and scripts.tsv
/// sha256 must each be the pinned one.
pub fn check_pin(p: &leaf_retrain::Pin, frames: usize, frames_sha256: &str, scripts_sha256: &str) -> Result<(), String> {
    if (p.frames, p.sha256.as_str(), p.scripts_sha256.as_str()) != (frames, frames_sha256, scripts_sha256) {
        return Err(format!(
            "{} '{}': the cache (frames {frames}, frames.u8 {frames_sha256}, scripts.tsv {scripts_sha256}) is not the pinned one (frames {}, {}, {})",
            p.set, p.condition, p.frames, p.sha256, p.scripts_sha256
        ));
    }
    Ok(())
}

/// Every seed range Part E2's sets must stay clear of, and E2's own, by name:
/// E2's six sets and their builder-commit smokes, Part E's registered sets and
/// test set, the validation episodes, the door-leaf check's visits and
/// replacements, the smoke base (with the diagnosis k = 48-71), the training
/// splits, and the diagnosis base 14000 + k. A later part's disjointness test
/// checks its own ranges against all of these (`e3`).
pub fn seed_ranges() -> Vec<(String, std::ops::Range<u64>)> {
    let range = |b: u64, n: usize| b..b + n as u64;
    let mut named: Vec<(String, std::ops::Range<u64>)> = E2Set::ALL.iter().map(|s| (s.name().to_string(), range(s.seed_base(), s.len()))).collect();
    for (i, s) in E2Set::ALL.iter().enumerate() {
        named.push((format!("E2 smoke {}", s.name()), range(E2_SMOKE_SEED_BASE + E2_SMOKE_STRIDE * i as u64, s.len())));
    }
    for s in Set::ALL {
        named.push((format!("Part E {}", s.name()), range(s.seed_base(), s.len())));
    }
    named.push(("validation".into(), range(crate::episodes::VALIDATION_SEED_BASE, 72)));
    named.push(("door-leaf visits".into(), range(door_leaf::VISIT_SEED_BASE, 48)));
    named.push(("door-leaf replacements".into(), range(door_leaf::REPLACEMENT_SEED_BASE, 48)));
    named.push(("smoke (and diagnosis k = 48-71)".into(), range(leaf_retrain::SMOKE_SEED_BASE, 72)));
    named.push(("training".into(), 12_000..12_003));
    named.push(("diagnosis 14000 + k".into(), 14_000..14_048));
    named
}

/// E-F's bars (1a) and (1b): a visit's long-stay alarm counts as late when it
/// comes more than this after the deadline: the commissioned dispatch's
/// escalation time (vigil-care `DEFAULT_ESCALATE_AFTER_S`), s.
pub const EF_LATE_AFTER_S: f32 = vigil_care::defaults::DEFAULT_ESCALATE_AFTER_S;
/// E-F, reported only: an alarm more than this before the deadline is early, s.
pub const EF_EARLY_BEFORE_S: f32 = 5.0;

/// One E-F visit's long-stay outcome against its true deadline.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LongStayOutcome {
    /// The first LongBathroomStay raised inside the stay [true entry, true
    /// exit], its time minus the deadline (true entry + `long_bathroom_s`), s.
    pub delay_s: Option<f32>,
    /// No LongBathroomStay inside the stay (bar (1a)/(1b)).
    pub missed: bool,
    /// Raised more than `EF_LATE_AFTER_S` after the deadline (bar (1a)/(1b)).
    pub late: bool,
    /// Raised more than `EF_EARLY_BEFORE_S` before it (reported).
    pub early: bool,
    /// LongBathroomStay alerts outside the stay, or after the first inside it (harm).
    pub false_alerts: usize,
}

impl LongStayOutcome {
    /// Missed or late: what bars (1a), (1b) and (2) are about.
    pub fn fails(&self) -> bool {
        self.missed || self.late
    }
}

/// The outcome of one visit: frame times `t`, whether the resident's truth is
/// InBathroom per frame, the frames that raised LongBathroomStay, and the
/// long-stay time (`CareConfig::part_e_registered().long_bathroom_s`).
pub fn long_stay_outcome(t: &[f32], inside: &[bool], raised: &[usize], long_bathroom_s: f32) -> Result<LongStayOutcome, String> {
    if t.len() != inside.len() {
        return Err(format!("{} frame times, {} truth states", t.len(), inside.len()));
    }
    let entry = inside.iter().position(|&x| x).ok_or("no true stay")?;
    let exit = (entry..inside.len()).find(|&i| !inside[i]).unwrap_or(inside.len() - 1);
    let deadline = t[entry] + long_bathroom_s;
    let during: Vec<usize> = raised.iter().copied().filter(|&i| i >= entry && i <= exit).collect();
    let first = during.iter().copied().min();
    let delay_s = first.map(|i| t[i] - deadline);
    let missed = first.is_none();
    Ok(LongStayOutcome {
        delay_s,
        missed,
        late: delay_s.is_some_and(|d| d > EF_LATE_AFTER_S),
        early: delay_s.is_some_and(|d| d < -EF_EARLY_BEFORE_S),
        false_alerts: raised.len() - usize::from(!missed),
    })
}

/// Part E's bars, which Part E2 keeps: every threshold of E.4 (a) to (f),
/// (d) as Part E's Amendment 1 has it ((d1) and (d2)), each with the line of
/// Part E's registration (`leaf_retrain::REGISTRATION`) that states it and
/// the words on that line. A numeric threshold carries the value the code
/// uses, which must be the first number in its words. A comparison with the
/// control or with P0 carries none: Part E's code makes it (`leaf_retrain`),
/// and only its words are checked. A test checks every row against the file,
/// so a quoted line that moves or changes fails it.
pub fn part_e_bars() -> Vec<(&'static str, Option<f64>, usize, &'static str)> {
    let n44 = Some(leaf_retrain::N44_AT_LEAST as f64);
    let margin = Some(leaf_retrain::P95_MARGIN_M as f64);
    vec![
        // (a) the leaf.
        ("door_leaf::RESAMPLES", Some(door_leaf::RESAMPLES as f64), 234, "2,000 resamples"),
        ("door_leaf::BOOTSTRAP_SEED", Some(door_leaf::BOOTSTRAP_SEED as f64), 234, "seed 104"),
        ("door_leaf::BOUND_LEVEL, %", Some(door_leaf::BOUND_LEVEL * 100.0), 234, "one-sided 95 %"),
        ("door_leaf::RECALL_DROP_MAX_PP", Some(door_leaf::RECALL_DROP_MAX_PP), 235, "at most 1.0 pp"),
        ("door_leaf::FALSE_PEOPLE_INCREASE_MAX", Some(door_leaf::FALSE_PEOPLE_INCREASE_MAX), 236, "at most 1.0 per 1,000 frames"),
        ("(a) false falls", None, 237, "False falls, both counts, at most the control's."),
        ("(a) false bathroom outputs", None, 238, "False bathroom outputs, both counts, at most the control's."),
        ("(a) entry, held and return", None, 239, "Entry, held and return: no added miss against the control."),
        // (b) N-44's bathroom rules.
        ("leaf_retrain::N44_AT_LEAST (entry)", n44, 242, "at least 46 of 48 visits"),
        ("leaf_retrain::VISITS", Some(leaf_retrain::VISITS as f64), 242, "of 48 visits"),
        ("leaf_retrain::N44_AT_LEAST (held)", n44, 243, "at least 46 of 48"),
        ("door_leaf::return_window_s()", Some(door_leaf::return_window_s() as f64), 244, "within 1.5 s"),
        ("leaf_retrain::N44_AT_LEAST (return)", n44, 244, "at least 46 of 48"),
        ("(b) false InBathroom and LongBathroomStay on E-A", None, 245, "P1's counts at most P0's"),
        // (c) F3's safety.
        ("metrics::SAME_PERSON_M", Some(crate::metrics::SAME_PERSON_M as f64), 250, "within 1.0 m of the true resident"),
        ("(c) wrong hand-overs", None, 250, "wrong hand-overs 0"),
        ("(c) premature exits", None, 251, "premature exits 0"),
        // (d) F4, as Amendment 1 has it: (d1) the entry, (d2) the timer.
        ("leaf_retrain::LONG_STAY_HABITS, E-E's stays", Some(leaf_retrain::LONG_STAY_HABITS.len() as f64), 318, "each on all 3 long stays of E-E"),
        ("door_leaf::entry_window_s()", Some(door_leaf::entry_window_s() as f64), 319, "the entry window after it (1.1 s"),
        ("(d2) the timer", None, 320, "raised on the first frame strictly after `since` + `CareConfig::long_bathroom_s`"),
        ("1 / episodes::RATE_HZ, s", Some(1.0 / crate::episodes::RATE_HZ as f64), 320, "at most one frame (1/`RATE_HZ`, 0.2 s) past it and never before"),
        ("CareConfig::part_e_registered().long_bathroom_s", Some(vigil_care::CareConfig::part_e_registered().long_bathroom_s as f64), 229, "`CareConfig::long_bathroom_s` (1,200 s)"),
        // (e) regression.
        ("(e) falls", None, 256, "Falls detected at least P0's, and false falls at most P0's."),
        ("(e) bed exits", None, 257, "Bed exits detected at least P0's, and false bed exits at most P0's."),
        ("(e) walking without the aid", None, 258, "False 'walking without the aid' at most P0's."),
        ("leaf_retrain::AGREEMENT_DROP_MAX_PP", Some(leaf_retrain::AGREEMENT_DROP_MAX_PP), 259, "at most 1.0 pp (paired bootstrap)"),
        ("leaf_retrain::P95_MARGIN_M (aid placement)", margin, 260, "at most P0's + 0.05 m"),
        // (f) the posture-switch seam.
        ("leaf_retrain::P95_MARGIN_M (placement jump)", margin, 263, "P1's p95 at most P0's p95 + 0.05 m"),
        ("leaf_retrain::BREAK_WINDOW_S", Some(leaf_retrain::BREAK_WINDOW_S as f64), 264, "within 1 s of a switch"),
        ("(f) breaks", None, 264, "P1's count at most P0's"),
    ]
}

/// Bar (2)'s mechanism: why a missed or late visit's InBathroom ended early,
/// one of the three residual mechanisms the registration states, or other;
/// on the shipped configuration also N-44's entry miss (E2.12,
/// `classify_shipped`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mechanism {
    /// A second figure near the companion: the identity's first holder of the
    /// run that ended the stay was first reported during the stay, within
    /// `metrics::SAME_PERSON_M` of a true person who is not the resident.
    Split,
    /// The hand-over re-pick: the first holder had been reported as staff (not
    /// the resident) before it took the identity, and it took it from another
    /// track that held the identity the frame before.
    RePick,
    /// The tracker switch: the first holder was paired (frame_pairs) with a
    /// person other than the resident, then with the resident, before the leave.
    Switch,
    /// N-44's entry miss, on the shipped configuration only (E2.12,
    /// `classify_shipped`; never returned by `classify`): the visit started
    /// late or never because the state filter's gone rule called OutOfView,
    /// not InBathroom, at the true entry, the resident's own track having
    /// been last placed farther than `bathroom_door_m` from the bathroom door
    /// zone.
    EntryMissed,
    /// Anything else: bar (2) fails.
    Other,
}

/// Which end of the visit a shipped-configuration failure is classed by
/// (`classify_shipped`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    /// The care engine confirmed InBathroom on no frame of the true stay, or
    /// first did so more than `EF_LATE_AFTER_S` after the true entry.
    Start,
    /// The care engine's visit ended inside the true stay before any
    /// LongBathroomStay of it.
    End,
}

/// One frame as bar (2) reads it: the true people (id, the resident?,
/// position) and the perceived people (track, taken for the resident?,
/// position).
#[derive(Clone, Debug, Default)]
pub struct View {
    pub truth: Vec<(String, bool, [f32; 2])>,
    pub seen: Vec<(u32, bool, Option<[f32; 2]>)>,
}

/// Classify the visit whose care state left InBathroom while the truth was
/// still InBathroom at frame `leave`, the true stay being frames [`entry`,
/// `exit`).
pub fn classify(views: &[View], entry: usize, exit: usize, leave: usize) -> Mechanism {
    let holder = |i: usize| views.get(i).and_then(|v| v.seen.iter().find(|q| q.1).map(|q| q.0));
    // The first holder of the run that holds the identity at the leave.
    let Some(mut f0) = (0..=leave.min(views.len().saturating_sub(1))).rev().find(|&i| holder(i).is_some()) else {
        return Mechanism::Other;
    };
    let r = holder(f0).expect("found");
    while f0 > 0 && holder(f0 - 1) == Some(r) {
        f0 -= 1;
    }
    let partner = |i: usize| -> Option<(String, bool)> {
        let v = &views[i];
        let pos: Vec<[f32; 2]> = v.truth.iter().map(|x| x.2).collect();
        let at: Vec<Option<[f32; 2]>> = v.seen.iter().map(|q| q.2).collect();
        let j = v.seen.iter().position(|q| q.0 == r)?;
        door_leaf::frame_pairs(&pos, &at).into_iter().find(|(_, pj)| *pj == j).map(|(ti, _)| (v.truth[ti].0.clone(), v.truth[ti].1))
    };
    let first = (0..views.len()).find(|&i| views[i].seen.iter().any(|q| q.0 == r)).unwrap_or(f0);
    let near_other = |i: usize| {
        let Some(p) = views[i].seen.iter().find(|q| q.0 == r).and_then(|q| q.2) else { return false };
        views[i].truth.iter().any(|x| !x.1 && (x.2[0] - p[0]).hypot(x.2[1] - p[1]) <= crate::metrics::SAME_PERSON_M)
    };
    if first >= entry && first < exit && near_other(first) {
        return Mechanism::Split;
    }
    let staff_before = (first..f0).any(|i| views[i].seen.iter().any(|q| q.0 == r && !q.1));
    let from_other = f0 > 0 && holder(f0 - 1).is_some_and(|h| h != r);
    if staff_before && from_other && partner(f0).is_some_and(|(_, resident)| !resident) {
        return Mechanism::RePick;
    }
    let mut with_other = false;
    for i in first..=leave.min(views.len() - 1) {
        match partner(i) {
            Some((_, false)) => with_other = true,
            Some((_, true)) if with_other => return Mechanism::Switch,
            _ => {}
        }
    }
    Mechanism::Other
}

/// Bar (2) on the shipped configuration, (M1, P0), as the registration's
/// E2.12 states it: one missed or late E-F visit classed by the cause that
/// made it fail, from the run's own signals. Per frame: `views` (the true
/// people and the tracks), `t` (s), `perceived` (the perceiver's resident
/// state) and `confirmed` (the care engine's confirmed state after the
/// frame); `raised`, the frames that raised LongBathroomStay; the true stay
/// [`entry`, `exit`); `door_m`, the state filter's `bathroom_door_m`, and
/// `door_dist`, a floor point's distance to the bathroom door zone
/// (`RoomContext::dist_to_bathroom_door`, the filter's own measure).
/// - By its start, when the care engine confirms InBathroom on no frame of
///   the stay, or first does so more than `EF_LATE_AFTER_S` after the true
///   entry (its alarm then comes after the deadline + `EF_LATE_AFTER_S`,
///   whatever follows): `EntryMissed` if `entry_missed` finds N-44's entry,
///   else Other.
/// - Else by its end: the first frame of the stay after that confirmation
///   whose confirmed state is neither InBathroom nor OutOfView (vigil-care
///   ends the visit there; OutOfView continues it), with no LongBathroomStay
///   raised from the confirmation to it, classed there by `classify`
///   (unchanged); Other with no such frame.
///
/// Returns the class, the cause and the frame it is classed at (the end, or
/// the OutOfView of N-44's entry; None for a start classed Other).
#[allow(clippy::too_many_arguments)]
pub fn classify_shipped(
    views: &[View],
    t: &[f32],
    perceived: &[vigil_core::state::PersonState],
    confirmed: &[Option<vigil_core::state::PersonState>],
    raised: &[usize],
    entry: usize,
    exit: usize,
    door_m: f32,
    door_dist: &dyn Fn([f32; 2]) -> f32,
) -> Result<(Mechanism, Cause, Option<usize>), String> {
    use vigil_core::state::PersonState::{InBathroom, OutOfView};
    let n = views.len();
    if t.len() != n || perceived.len() != n || confirmed.len() != n {
        return Err(format!("views {n}, times {}, perceived states {} and confirmed states {} differ in length", t.len(), perceived.len(), confirmed.len()));
    }
    if entry >= exit || exit > n {
        return Err(format!("the true stay [{entry}, {exit}) is not inside the {n} frames"));
    }
    let start = (entry..exit).find(|&i| confirmed[i] == Some(InBathroom));
    let Some(c) = start.filter(|&c| t[c] - t[entry] <= EF_LATE_AFTER_S) else {
        return Ok(match entry_missed(views, t, perceived, entry, door_m, door_dist) {
            Some(g) => (Mechanism::EntryMissed, Cause::Start, Some(g)),
            None => (Mechanism::Other, Cause::Start, None),
        });
    };
    let end = (c + 1..exit).find(|&i| !matches!(confirmed[i], Some(InBathroom) | Some(OutOfView)));
    Ok(match end {
        Some(e) if !raised.iter().any(|&r| r >= c && r < e) => (classify(views, entry, exit, e), Cause::End, Some(e)),
        _ => (Mechanism::Other, Cause::End, end),
    })
}

/// N-44's entry (ledger N-44), for `classify_shipped`: the frame g on which
/// the state filter's gone rule called OutOfView at the true entry, if all
/// three hold:
/// - S1: on the frame before the true entry the perceiver's state is neither
///   InBathroom nor OutOfView (the gone rule's own precondition, so its
///   decision comes at or after the entry);
/// - S2: the first frame g from the entry on whose perceiver state is
///   InBathroom or OutOfView is OutOfView, within `door_leaf::entry_window_s()`
///   of the entry;
/// - S3: on k, the last frame before g on which a track is taken for the
///   resident and placed (the filter's last position), that track is her own
///   (its last pairing with a true person by `door_leaf::frame_pairs`, at or
///   before k, is with the resident) and is placed farther than `door_m` from
///   the bathroom door zone.
///
/// The verdict of `entry_conditions`, which holds the logic.
fn entry_missed(views: &[View], t: &[f32], perceived: &[vigil_core::state::PersonState], entry: usize, door_m: f32, door_dist: &dyn Fn([f32; 2]) -> f32) -> Option<usize> {
    entry_conditions(views, t, perceived, entry, door_m, door_dist).holds()
}

/// N-44's entry conditions S1-S3 (`entry_missed`) at one visit's true entry,
/// each with what it read, so a diagnosis can show which one fails. A
/// condition that needs another's frame is not met when that frame is missing.
#[derive(Clone, Debug, PartialEq)]
pub struct EntryConditions {
    /// The perceiver's state on the frame before the true entry (None: the entry is the first frame).
    pub before_entry: Option<vigil_core::state::PersonState>,
    /// S1: that state is neither InBathroom nor OutOfView.
    pub s1: bool,
    /// The first frame g from the entry on whose state is InBathroom or
    /// OutOfView: g, that state, and its time after the entry, s.
    pub first_gone: Option<(usize, vigil_core::state::PersonState, f32)>,
    /// S2: that state is OutOfView, within `door_leaf::entry_window_s()` of the entry.
    pub s2: bool,
    /// The last frame k before g on which a track is taken for the resident and
    /// placed: k, the track, its position, its distance to the bathroom door
    /// zone, and its last pairing at or before k (`paired_with`: Some(true) with
    /// her, Some(false) with another true person, None never paired).
    pub last_sighting: Option<(usize, u32, [f32; 2], f32, Option<bool>)>,
    /// S3: that track is her own and is placed farther than `door_m` from the zone.
    pub s3: bool,
}

impl EntryConditions {
    /// The frame g of N-44's entry miss when all three hold.
    pub fn holds(&self) -> Option<usize> {
        (self.s1 && self.s2 && self.s3).then(|| self.first_gone.map(|g| g.0)).flatten()
    }
}

/// `entry_missed`'s three conditions, each evaluated and kept (`EntryConditions`).
pub fn entry_conditions(views: &[View], t: &[f32], perceived: &[vigil_core::state::PersonState], entry: usize, door_m: f32, door_dist: &dyn Fn([f32; 2]) -> f32) -> EntryConditions {
    use vigil_core::state::PersonState::{InBathroom, OutOfView};
    let before_entry = entry.checked_sub(1).map(|i| perceived[i]);
    let s1 = before_entry.is_some_and(|s| !matches!(s, InBathroom | OutOfView));
    let first_gone = (entry..perceived.len()).find(|&i| matches!(perceived[i], InBathroom | OutOfView)).map(|g| (g, perceived[g], t[g] - t[entry]));
    let s2 = first_gone.is_some_and(|(_, s, dt)| s == OutOfView && dt <= door_leaf::entry_window_s());
    let last_sighting = first_gone.and_then(|(g, _, _)| {
        let (k, track, at) = (0..g).rev().find_map(|i| views[i].seen.iter().find(|q| q.1).and_then(|q| q.2.map(|p| (i, q.0, p))))?;
        let pairing = (0..=k).rev().find_map(|i| paired_with(&views[i], track));
        Some((k, track, at, door_dist(at), pairing))
    });
    let s3 = last_sighting.is_some_and(|(_, _, _, dist, pairing)| pairing == Some(true) && dist > door_m);
    EntryConditions { before_entry, s1, first_gone, s2, last_sighting, s3 }
}

/// Whether `track` is paired with the resident on this frame (`door_leaf::frame_pairs`,
/// within `metrics::SAME_PERSON_M`): Some(true) with her, Some(false) with
/// another true person, None when it is not paired or not reported.
pub fn paired_with(v: &View, track: u32) -> Option<bool> {
    let pos: Vec<[f32; 2]> = v.truth.iter().map(|x| x.2).collect();
    let at: Vec<Option<[f32; 2]>> = v.seen.iter().map(|q| q.2).collect();
    let j = v.seen.iter().position(|q| q.0 == track)?;
    door_leaf::frame_pairs(&pos, &at).into_iter().find(|(_, pj)| *pj == j).map(|(ti, _)| v.truth[ti].1)
}

/// One leave of InBathroom that F3's safety (E.4 (c)) counts against a
/// configuration: the frame the care engine left InBathroom, whether it is a
/// wrong hand-over and whether it is a premature exit.
#[derive(Clone, Debug, PartialEq)]
pub struct FailingLeave {
    pub frame: usize,
    pub wrong: bool,
    pub premature: bool,
    /// `classify`'s class, for a premature exit only: its contract is a leave
    /// while the truth is still InBathroom. None: a wrong hand-over at or
    /// after the true exit, outside that contract (classed by hand, frame by
    /// frame).
    pub class: Option<Mechanism>,
}

/// N-44 cycle 2's diagnosis (`--part-e2-classify`): every leave of one visit
/// that `leaf_retrain::leaves` counts as a wrong hand-over or a premature exit,
/// found by the same test on the same frames, each premature exit classed by
/// `classify`. `gap[k]`: the person taken for the resident to the true resident
/// on frame k, m (`door_leaf::resident_gaps`; None: no one taken or no resident).
pub fn failing_leaves(
    views: &[View],
    truth: &[Option<vigil_core::state::PersonState>],
    confirmed: &[Option<vigil_core::state::PersonState>],
    gap: &[Option<f32>],
) -> Result<Vec<FailingLeave>, String> {
    use vigil_core::state::PersonState;
    if views.len() != truth.len() || confirmed.len() != truth.len() || gap.len() != truth.len() {
        return Err(format!("views {}, truth {}, states {} and gaps {} differ in length", views.len(), truth.len(), confirmed.len(), gap.len()));
    }
    let inside = |s: &Option<PersonState>| *s == Some(PersonState::InBathroom);
    let entry = truth.iter().position(inside).ok_or("the visit's truth is never InBathroom")?;
    let exit = (entry..truth.len()).find(|&i| !inside(&truth[i])).unwrap_or(truth.len());
    let mut out = Vec::new();
    for k in 1..confirmed.len() {
        if inside(&confirmed[k - 1]) && !inside(&confirmed[k]) {
            let wrong = !gap[k].is_some_and(|g| g <= crate::metrics::SAME_PERSON_M);
            let premature = inside(&truth[k]);
            if wrong || premature {
                out.push(FailingLeave { frame: k, wrong, premature, class: premature.then(|| classify(views, entry, exit, k)) });
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Part E2's registration. Its frozen text (r6, the document without its
    /// pins table and without the amendment appended after it) has this
    /// sha256, as the engineering review recorded it on 2026-11-22. Only these tests
    /// read the E2 document; the scorer never does.
    const REGISTRATION: &str = "docs/results/perception_part_e2_preregistration.md";
    const REGISTRATION_FROZEN_SHA256: &str = "88aa157a4d1c398bffdcae1ed94478161f8cd3984d3a1bfc46bccdac4eec69f5";
    /// The amendment appended after the freeze (E2.12, 2026-11-24), from its
    /// heading up to the result's, after one blank line: its bytes have this
    /// sha256, the text the engineering review approved before any E-F frame was
    /// rendered.
    const AMENDMENT_HEADING: &str = "## E2.12 Amendment (2026-11-24)";
    const AMENDMENT_SHA256: &str = "32ec1aa57d91da914f9e872384dac2dce1ba4092150a1f437d9f1aab7046a202";
    /// E-F's result appended after the amendment (E2.13, 2026-11-25), from its
    /// heading up to the next amendment's, after one blank line: its bytes
    /// have this sha256, the text the engineering review approved after E-F's one
    /// scoring.
    const RESULT_HEADING: &str = "## E2.13 Result (2026-11-25)";
    const RESULT_SHA256: &str = "252abb05dfa628153ec93d216c8be31ad60fe1153407605fcf711568ee673fc4";
    /// The dated amendment appended after the result (2026-12-07, approved by
    /// the owner that day), from its heading to the end of the document, after
    /// one blank line: the smoke grid's path words cut to repo-relative. Its
    /// bytes have this sha256.
    const PATHS_AMENDMENT_HEADING: &str = "## Amendment 2026-12-07";
    const PATHS_AMENDMENT_SHA256: &str = "67d505d2c78effca19aba361c84ee2546f70b84522f1f3414c6abae6ce617206";
    /// The builder-commit smoke's files (E2.8 step 2), each byte-identical to
    /// the run's but the grid's table, whose path words were cut to
    /// repo-relative on 2026-12-07 (the amendment above; the table as the run
    /// wrote it has the sha256 the grid's log records). The note was frozen
    /// before the smoke ran. The grid's table and the render's and grid's logs
    /// land beside it.
    const SMOKE_FILES: [(&str, &str); 4] = [
        ("docs/results/perception_part_e2_f7_smoke_note.md", "a974aa29c68aa4de1b9a312ea5c43816e531454bb56c1860c2d8c5662e71e735"),
        ("docs/results/perception_part_e2_f7_smoke_grid.txt", "d2902f4892b4c2b4177510ba4e567a94b887278d0dec491f1f5f7bb185949802"),
        ("docs/results/perception_part_e2_f7_smoke_render.log", "d30afb7148ebbf6b58cb463070ad0bef6de3212c3c550aee4a73c64769b9f21a"),
        ("docs/results/perception_part_e2_f7_smoke_grid.log", "20c924a4ec690d4d4ad7ddb042ea6f90dca78f82c6b3fc6fe2861d8599e90516"),
    ];

    fn read_doc(path: &str) -> Vec<u8> {
        std::fs::read(format!("{}/../../../{path}", env!("CARGO_MANIFEST_DIR"))).unwrap_or_else(|e| panic!("{path}: {e}"))
    }

    fn registration() -> String {
        String::from_utf8(read_doc(REGISTRATION)).unwrap()
    }

    /// The document without its pins table: the table's lines and the blank
    /// line after them taken out, every other byte kept.
    fn frozen_text(doc: &str) -> String {
        let lines: Vec<&str> = doc.split_inclusive('\n').collect();
        let head = lines.iter().position(|l| l.trim_end() == leaf_retrain::PINS_HEADER).expect("the pins table");
        let end = head + lines[head..].iter().take_while(|l| l.starts_with('|')).count();
        assert_eq!(lines.get(end).map(|l| l.trim_end()), Some(""), "a blank line after the pins table");
        lines[..head].iter().chain(&lines[end + 1..]).copied().collect()
    }

    /// The document split at the blank lines before the amendment's heading,
    /// the result's and the 2026-12-07 amendment's: the frozen text with its
    /// pins table, the amendment, the result, and the 2026-12-07 amendment to
    /// the end.
    fn split_amendment(doc: &str) -> (&str, &str, &str, &str) {
        let at = doc.find(&format!("\n\n{AMENDMENT_HEADING}")).expect("the amendment (E2.12)");
        let (frozen, rest) = (&doc[..at + 1], &doc[at + 2..]);
        let end = rest.find(&format!("\n\n{RESULT_HEADING}")).expect("the result (E2.13) after the amendment");
        let (amendment, rest) = (&rest[..end + 1], &rest[end + 2..]);
        let paths = rest.find(&format!("\n\n{PATHS_AMENDMENT_HEADING}")).expect("the 2026-12-07 amendment after the result");
        (frozen, amendment, &rest[..paths + 1], &rest[paths + 2..])
    }

    /// The pins row (E2.8 step 5), the amendment (E2.12), the result (E2.13)
    /// and the amendment of 2026-12-07: the registration is its frozen text,
    /// plus the pins table, plus the amendment, the result and the 2026-12-07
    /// amendment, each after one blank line, and nothing else; and the smoke's
    /// note and its companion files are the run's, byte for byte, the grid's
    /// table with its path words cut.
    #[test]
    fn the_registration_is_its_frozen_text_plus_the_pins_its_amendment_and_its_result_and_the_smoke_files_are_the_runs() {
        let reg = registration();
        let (frozen, amendment, result, paths) = split_amendment(&reg);
        assert_eq!(crate::cloud_file::sha256_hex(frozen_text(frozen).as_bytes()), REGISTRATION_FROZEN_SHA256);
        assert_ne!(frozen_text(frozen), frozen, "the pins table is in the document");
        assert_eq!(crate::cloud_file::sha256_hex(amendment.as_bytes()), AMENDMENT_SHA256, "E2.12 as approved");
        assert_eq!(crate::cloud_file::sha256_hex(result.as_bytes()), RESULT_SHA256, "E2.13 as approved");
        assert_eq!(crate::cloud_file::sha256_hex(paths.as_bytes()), PATHS_AMENDMENT_SHA256, "the 2026-12-07 amendment as appended");
        assert_eq!(format!("{frozen}\n{amendment}\n{result}\n{paths}"), reg, "nothing else");
        for (path, sha) in SMOKE_FILES {
            assert_eq!(crate::cloud_file::sha256_hex(&read_doc(path)), sha, "{path}");
        }
    }

    /// F7's reach in the code is the value the registration states (E2.2),
    /// which the smoke's rule chose.
    #[test]
    fn f7s_reach_is_the_registered_value() {
        let reg = registration();
        let key = "`F7_RETURN_BATHROOM_M` = ";
        let lines: Vec<&str> = reg.lines().filter(|l| l.contains(key)).collect();
        let [line] = lines[..] else { panic!("{} lines state F7's value, not one", lines.len()) };
        // "`F7_RETURN_BATHROOM_M` = 0.900 m, the reach …" → "0.900".
        let value = line.split(key).nth(1).and_then(|r| r.split_once(" m,")).map(|(v, _)| v).expect("a value in m");
        assert_eq!(value, "0.900");
        assert_eq!(value.parse::<f32>().unwrap(), vigil_perception::F7_RETURN_BATHROOM_M);
    }

    /// E2_PINS is the registration's pins table, row for row. It pins each of
    /// E2-A to E2-E's nine caches once, as the scorer looks them up
    /// (`leaf_retrain::pin`): the scorer refuses a cache with no pin or two.
    /// It pins nothing else but E-F's one line, which its own row added (E2.8
    /// step 8, E2.12). Part E's test set is not E2's.
    #[test]
    fn the_pins_are_e2_a_to_e2_es_nine_caches_as_the_registration_tables_them() {
        assert_eq!(leaf_retrain::pins(&registration()).unwrap(), pins());
        let all = pins();
        let mut n = 0;
        for set in Set::VALIDATION {
            for c in leaf_retrain::conditions(set) {
                let p = leaf_retrain::pin(&all, c).unwrap();
                assert!(p.frames > 0 && door_leaf::is_sha256(&p.sha256) && door_leaf::is_sha256(&p.scripts_sha256), "{p:?}");
                n += 1;
            }
        }
        assert_eq!(n, 9);
        let ef = all.iter().filter(|p| p.set == "E-F").count();
        assert!(ef <= 1 && all.len() == n + ef, "{all:?}");
        assert!(ef == 1 || pin_for(&all, "E-F", "as scripted").is_err(), "E-F unpinned: refused");
        for c in leaf_retrain::conditions(Set::Test) {
            assert!(leaf_retrain::pin(&all, c).is_err());
        }
    }

    fn view(truth: &[(&str, bool, [f32; 2])], seen: &[(u32, bool, Option<[f32; 2]>)]) -> View {
        View { truth: truth.iter().map(|x| (x.0.to_string(), x.1, x.2)).collect(), seen: seen.to_vec() }
    }

    #[test]
    fn the_sets_have_their_sizes_scripts_and_disjoint_seed_ranges() {
        assert_eq!(E2Set::ALL.map(|s| s.len()), [72, 48, 48, 48, 3, 96]);
        assert_eq!(EF_CARER.arrive_s, 1_140.0);
        assert_eq!((EF_CARER.from_door_m, EF_CARER.role), (EC_CARER.from_door_m, EC_CARER.role));
        // E-F's stay ends 180 s after Part E's registered deadline: a late alarm (> EF_LATE_AFTER_S) is still inside it.
        let deadline = vigil_care::CareConfig::part_e_registered().long_bathroom_s;
        assert_eq!(EF_STAY_S - deadline, 180.0);
        assert!(EF_STAY_S - deadline > EF_LATE_AFTER_S);
        assert!(EF_CARER.arrive_s < deadline);
        for s in E2Set::ALL {
            assert!((s.len() as u64) < E2_SMOKE_STRIDE, "{}: the smoke's stride holds a full set", s.name());
        }
        // E2's own ranges and every earlier one (`seed_ranges`): Part E's registered sets and test, its smoke
        // base, the door-leaf check, F0's smoke, the training splits, and Part E2's diagnosis bases
        // (14000-14047, and k = 48-71 of the smoke base).
        let named = seed_ranges();
        assert_eq!(named.len(), 2 * E2Set::ALL.len() + Set::ALL.len() + 6);
        for (i, (an, a)) in named.iter().enumerate() {
            for (bn, b) in &named[i + 1..] {
                assert!(a.end <= b.start || b.end <= a.start, "{an} {a:?} and {bn} {b:?} overlap");
            }
        }
    }

    /// Part E2's caches never take a Part E cache's name (registered, smoke
    /// or test), nor one another's, so no E2 run reads or writes Part E's frames.
    #[test]
    fn no_e2_cache_has_a_part_e_caches_name() {
        let part_e: std::collections::HashSet<String> = leaf_retrain::CONDITIONS.iter().flat_map(|c| [c.dir_name(), c.smoke_dir_name()]).collect();
        let e2: Vec<String> = leaf_retrain::CONDITIONS
            .iter()
            .filter(|c| E2Set::ALL.iter().any(|s| s.part_e() == Some(c.set)))
            .flat_map(|c| [cache_dir_name(c, false), cache_dir_name(c, true)])
            .chain([ef_dir_name(false).to_string(), ef_dir_name(true).to_string()])
            .collect();
        assert_eq!(e2.len(), 2 * 9 + 2);
        assert_eq!(e2.iter().collect::<std::collections::HashSet<_>>().len(), e2.len());
        for n in &e2 {
            assert!(!part_e.contains(n) && n.contains("part_e2_"), "{n}");
        }
        assert_eq!((cache_dir_name(&leaf_retrain::CONDITIONS[6], false).as_str(), cache_dir_name(&leaf_retrain::CONDITIONS[6], true).as_str()), ("part_e2_ec_as_scripted", "smoke_part_e2_ec_as_scripted"));
    }

    /// A cache with no pin, a planted wrong frames hash, a wrong frame count
    /// and a wrong scripts hash are each refused; the pinned one passes.
    #[test]
    fn a_cache_without_its_pin_or_unlike_it_is_refused() {
        let (good, scripts) = ("a".repeat(64), "b".repeat(64));
        let rows = [("E-C", "as scripted", 100, good.as_str(), scripts.as_str())];
        let pins = pins_of(&rows);
        assert!(pin_for(&pins, "E-F", "as scripted").is_err(), "no pin: refused");
        let twice = pins_of(&[rows[0], rows[0]]);
        assert!(pin_for(&twice, "E-C", "as scripted").is_err(), "two pins: refused");
        let p = pin_for(&pins, "E-C", "as scripted").unwrap();
        assert!(check_pin(p, 100, &good, &scripts).is_ok());
        let mut planted = good.clone();
        planted.replace_range(0..1, "c");
        assert!(check_pin(p, 100, &planted, &scripts).is_err(), "a planted wrong frames hash: refused");
        assert!(check_pin(p, 99, &good, &scripts).is_err(), "a wrong frame count: refused");
        assert!(check_pin(p, 100, &good, &good).is_err(), "a wrong scripts hash: refused");
        assert!(E2_PINS.is_empty() || super::pins().iter().all(|p| p.sha256.len() == 64 && p.scripts_sha256.len() == 64));
    }

    /// Every Part E bar the scorer keeps is the value its quoted line of Part
    /// E's registration states (the line read from the file, not copied).
    #[test]
    fn the_part_e_bars_are_the_registrations_lines() {
        let reg = std::fs::read_to_string(format!("{}/../../../{}", env!("CARGO_MANIFEST_DIR"), leaf_retrain::REGISTRATION)).unwrap();
        let lines: Vec<&str> = reg.lines().collect();
        // The first whitespace-separated word that is a number once its
        // thousands commas and brackets are dropped ("2,000", "(1.1"; not "P0's").
        let first_number = |words: &str| words.split_whitespace().find_map(|w| w.replace(',', "").trim_matches(|c| matches!(c, '(' | ')' | ';' | ':')).parse::<f64>().ok());
        let bars = part_e_bars();
        for (name, value, line, words) in &bars {
            let text = lines.get(line - 1).unwrap_or_else(|| panic!("{name}: line {line} is past the file's end"));
            assert!(text.contains(words), "{name}: line {line} no longer says {words:?}: {text}");
            if let Some(v) = value {
                let shown = first_number(words).unwrap_or_else(|| panic!("{name}: no number in {words:?}"));
                assert!((shown - v).abs() < 1e-6, "{name}: {words:?} states {shown}, the code uses {v}");
            }
        }
        // Every check of E.4 (a) to (f) has its line: (a) 234-239, (b) 242-245, (c) 250-251,
        // (d) as amended 318-320 (with long_bathroom_s's value, 229), (e) 256-260, (f) 263-264.
        let quoted: std::collections::BTreeSet<usize> = bars.iter().map(|b| b.2).collect();
        let want: std::collections::BTreeSet<usize> = [234, 235, 236, 237, 238, 239, 242, 243, 244, 245, 250, 251, 318, 319, 320, 229, 256, 257, 258, 259, 260, 263, 264].into();
        assert_eq!(quoted, want);
        assert!(first_number("P0's + 0.05 m") == Some(0.05) && first_number("(1,200 s)") == Some(1200.0) && first_number("P1's counts").is_none());
    }

    #[test]
    fn a_long_stay_alarm_is_on_time_late_early_or_missed_against_the_deadline() {
        // 1 Hz frames; the true stay from frame 10 to 1,400 (exclusive); the deadline at 10 + 1,200 = 1,210 s.
        let t: Vec<f32> = (0..1_500).map(|i| i as f32).collect();
        let inside: Vec<bool> = (0..1_500).map(|i| (10..1_400).contains(&i)).collect();
        let on = long_stay_outcome(&t, &inside, &[1_211], 1_200.0).unwrap();
        assert_eq!((on.delay_s, on.fails(), on.early, on.false_alerts), (Some(1.0), false, false, 0));
        let late = long_stay_outcome(&t, &inside, &[1_331], 1_200.0).unwrap();
        assert!(late.late && late.fails() && !late.missed);
        let missed = long_stay_outcome(&t, &inside, &[1_450], 1_200.0).unwrap();
        assert!(missed.missed && missed.fails() && missed.false_alerts == 1, "an alarm after the exit is not this stay's");
        let early = long_stay_outcome(&t, &inside, &[1_200, 1_215], 1_200.0).unwrap();
        assert!(early.early && !early.fails() && early.false_alerts == 1);
        assert!(long_stay_outcome(&t, &[false; 1_500], &[], 1_200.0).is_err());
    }

    /// The resident (r) is in the bathroom (not seen); the companion (c) stands
    /// near the door. Frames 0-4 before the stay's leave at frame 5.
    #[test]
    fn bar_2_classes_a_split_a_re_pick_and_a_switch_and_else_other() {
        let r = ("r", true, [5.0, 3.0]);
        let c = ("c", false, [3.5, 3.8]);
        // Split: track 7 first reported during the stay 0.3 m from the companion, takes the identity at frame 3.
        let split: Vec<View> = (0..6)
            .map(|i| if i < 3 { view(&[r, c], &[(1, false, Some([3.5, 3.8]))]) } else { view(&[r, c], &[(1, false, Some([3.5, 3.8])), (7, true, Some([3.6, 3.5]))]) })
            .collect();
        assert_eq!(classify(&split, 0, 100, 5), Mechanism::Split);
        // Re-pick: the identity is on track 7 at frame 2, then moves to track 1, reported as staff since before the stay.
        let repick: Vec<View> = (0..6)
            .map(|i| match i {
                0 | 1 => view(&[r, c], &[(1, false, Some([3.5, 3.8]))]),
                2 => view(&[r, c], &[(1, false, Some([3.5, 3.8])), (7, true, Some([3.6, 3.5]))]),
                _ => view(&[r, c], &[(1, true, Some([3.5, 3.8]))]),
            })
            .collect();
        assert_eq!(classify(&repick, 1, 100, 5), Mechanism::RePick, "track 1 was first seen before the stay (frame 0 < entry 1)");
        // Switch: track 1, paired with the companion, moves onto the resident (out of the bathroom) and holds the identity.
        let r_out = ("r", true, [4.0, 3.5]);
        let switch: Vec<View> = (0..6)
            .map(|i| if i < 3 { view(&[r_out, c], &[(1, false, Some([3.5, 3.8]))]) } else { view(&[r_out, c], &[(1, true, Some([4.0, 3.5]))]) })
            .collect();
        assert_eq!(classify(&switch, 10, 100, 5), Mechanism::Switch, "first reported before the stay, so not a split");
        // Other: nobody holds the identity, or the holder is a figure far from everyone.
        let nobody: Vec<View> = (0..6).map(|_| view(&[r, c], &[(1, false, Some([3.5, 3.8]))])).collect();
        assert_eq!(classify(&nobody, 0, 100, 5), Mechanism::Other);
        let far: Vec<View> = (0..6).map(|i| if i < 3 { view(&[r, c], &[]) } else { view(&[r, c], &[(9, true, Some([0.5, 1.2]))]) }).collect();
        assert_eq!(classify(&far, 0, 100, 5), Mechanism::Other, "a false figure at the west wall is not a stated mechanism");
    }

    /// The diagnosis' failing leaves: the leaves `leaf_retrain::leaves` counts
    /// (the same test on the same frames), each premature exit classed, a
    /// wrong hand-over at the return left unclassed, a correct leave not listed.
    #[test]
    fn failing_leaves_are_leaves_counted_and_only_premature_exits_are_classed() {
        use vigil_core::state::PersonState::{InBathroom, Standing};
        let r = ("r", true, [5.0, 3.0]);
        let c = ("c", false, [3.5, 3.8]);
        // Frames 0-9: the truth is InBathroom on 1-5, out from 6.
        let truth: Vec<_> = (0..10).map(|i| Some(if (1..6).contains(&i) { InBathroom } else { Standing })).collect();
        // The care state: in on 1-2, out at 3 (premature), in again on 4-6, out at 7 (after the exit).
        let confirmed: Vec<_> = (0..10).map(|i| Some(if matches!(i, 1 | 2 | 4 | 5 | 6) { InBathroom } else { Standing })).collect();
        // A split taker from frame 3 (first reported during the stay beside the companion).
        let views: Vec<View> = (0..10)
            .map(|i| if i < 3 { view(&[r, c], &[(1, false, Some([3.5, 3.8]))]) } else { view(&[r, c], &[(1, false, Some([3.5, 3.8])), (7, true, Some([3.6, 3.5]))]) })
            .collect();
        // The taker 1.6 m from the resident at frame 3, and at frame 7 (wrong); then 0.2 m (right).
        let gap: Vec<Option<f32>> = (0..10).map(|i| Some(if i == 3 || i == 7 { 1.6 } else { 0.2 })).collect();
        let f = failing_leaves(&views, &truth, &confirmed, &gap).unwrap();
        assert_eq!(
            f,
            vec![
                FailingLeave { frame: 3, wrong: true, premature: true, class: Some(Mechanism::Split) },
                FailingLeave { frame: 7, wrong: true, premature: false, class: None },
            ]
        );
        // Taken right at the return: that leave is not failing.
        let mut right = gap.clone();
        right[7] = Some(0.2);
        assert_eq!(failing_leaves(&views, &truth, &confirmed, &right).unwrap().len(), 1);
        // No one taken at the return counts as wrong, as leaf_retrain::leaves counts it.
        let mut none = gap.clone();
        none[7] = None;
        assert!(failing_leaves(&views, &truth, &confirmed, &none).unwrap()[1].wrong);
        assert!(failing_leaves(&views[..9], &truth, &confirmed, &gap).is_err(), "lengths that differ: refused");
    }

    /// `classify_shipped`'s synthetic visits: 5 Hz, frames 0-999, the true
    /// stay [10, 900); the bathroom door zone a point at (4.0, 3.0). The
    /// resident (r) stands at (3.0, 3.0) before the stay and is at (4.6, 3.0)
    /// inside it; the carer (c), from frame `carer_from`, at (3.6, 3.6).
    /// `tracks(i)` gives frame i's tracks, `perceived(i)` the perceiver's
    /// state and `confirmed(i)` the care engine's; `raised` the frames that
    /// raised LongBathroomStay.
    struct Shipped {
        views: Vec<View>,
        t: Vec<f32>,
        perceived: Vec<vigil_core::state::PersonState>,
        confirmed: Vec<Option<vigil_core::state::PersonState>>,
        raised: Vec<usize>,
    }

    const FRAMES: usize = 1_000;
    const ENTRY: usize = 10;
    const EXIT: usize = 900;

    fn shipped_visit(
        carer_from: usize,
        tracks: impl Fn(usize) -> Vec<(u32, bool, Option<[f32; 2]>)>,
        perceived: impl Fn(usize) -> vigil_core::state::PersonState,
        confirmed: impl Fn(usize) -> vigil_core::state::PersonState,
        raised: &[usize],
    ) -> Shipped {
        let views = (0..FRAMES)
            .map(|i| {
                let r = ("r", true, if i < ENTRY { [3.0, 3.0] } else { [4.6, 3.0] });
                let c = ("c", false, [3.6, 3.6]);
                let truth = if i >= carer_from { vec![r, c] } else { vec![r] };
                view(&truth, &tracks(i))
            })
            .collect();
        Shipped {
            views,
            t: (0..FRAMES).map(|i| i as f32 / 5.0).collect(),
            perceived: (0..FRAMES).map(&perceived).collect(),
            confirmed: (0..FRAMES).map(|i| Some(confirmed(i))).collect(),
            raised: raised.to_vec(),
        }
    }

    fn door(p: [f32; 2]) -> f32 {
        (p[0] - 4.0).hypot(p[1] - 3.0)
    }

    fn shipped(v: &Shipped) -> (Mechanism, Cause, Option<usize>) {
        classify_shipped(&v.views, &v.t, &v.perceived, &v.confirmed, &v.raised, ENTRY, EXIT, vigil_perception::state::BATHROOM_DOOR_M, &door).unwrap()
    }

    /// Her own track (0) on her until the frame before the entry, where it is
    /// last placed at `last`; nothing after it.
    fn own_track_last_at(last: [f32; 2]) -> impl Fn(usize) -> Vec<(u32, bool, Option<[f32; 2]>)> {
        move |i| match i {
            _ if i + 1 < ENTRY => vec![(0, true, Some([3.0, 3.1]))],
            _ if i + 1 == ENTRY => vec![(0, true, Some(last))],
            _ => vec![],
        }
    }

    /// Bar (2) on the shipped configuration (E2.12): a visit that failed by
    /// its end is classed at the frame the care engine's visit ended, by
    /// `classify`: a split, a re-pick and a tracker switch, each with the
    /// start on time (InBathroom confirmed 1.0 s after the true entry) and the
    /// visit ended at frame 505 (Standing).
    #[test]
    fn the_shipped_line_classes_a_failure_by_its_end_as_a_split_a_re_pick_or_a_switch() {
        use vigil_core::state::PersonState::{InBathroom, Standing, Walking};
        let perceived = |i: usize| if i < ENTRY + 3 { Walking } else if i < 505 { InBathroom } else { Standing };
        let confirmed = |i: usize| if i < ENTRY + 5 { Walking } else if i < 505 { InBathroom } else { Standing };
        // 1. Split: track 7 first reported at frame 500, 0.14 m from the carer (arrived at 500), takes the identity at 501.
        let split = shipped_visit(500, |i| if i < 500 { vec![] } else { vec![(7, i > 500, Some([3.7, 3.5]))] }, perceived, confirmed, &[]);
        assert_eq!(shipped(&split), (Mechanism::Split, Cause::End, Some(505)));
        // 2. Re-pick: the carer is in the room from frame 0 on track 1, reported as staff; the identity is on
        //    track 7 at frame 500, then on track 1 from 501.
        let repick = shipped_visit(
            0,
            |i| match i {
                _ if i < 500 => vec![(1, false, Some([3.6, 3.6]))],
                500 => vec![(1, false, Some([3.6, 3.6])), (7, true, Some([3.6, 3.4]))],
                _ => vec![(1, true, Some([3.6, 3.6]))],
            },
            perceived,
            confirmed,
            &[],
        );
        assert_eq!(shipped(&repick), (Mechanism::RePick, Cause::End, Some(505)));
        // 3. Switch: track 1, on the carer from frame 0, moves at frame 501 onto the resident at the door
        //    (0.14 m from her) and is taken for her; nobody holds the identity before it.
        let switch = shipped_visit(0, |i| if i < 501 { vec![(1, false, Some([3.6, 3.6]))] } else { vec![(1, true, Some([4.5, 3.1]))] }, perceived, confirmed, &[]);
        assert_eq!(shipped(&switch), (Mechanism::Switch, Cause::End, Some(505)));
    }

    /// Bar (2) on the shipped configuration (E2.12): N-44's entry miss. Her own
    /// track is last placed at (2.4, 2.0), 1.17 m from her (unpaired on that
    /// frame: its last pairing, the frame before, is with her) and 1.89 m from
    /// the bathroom door zone; the perceiver calls OutOfView 0.4 s after the
    /// entry; the care engine never confirms InBathroom.
    #[test]
    fn the_shipped_line_classes_a_failure_by_its_start_as_n44s_entry_miss() {
        use vigil_core::state::PersonState::{OutOfView, Walking};
        let perceived = |i: usize| if i < ENTRY + 2 { Walking } else { OutOfView };
        let confirmed = |i: usize| if i < ENTRY + 5 { Walking } else { OutOfView };
        let missed = shipped_visit(FRAMES, own_track_last_at([2.4, 2.0]), perceived, confirmed, &[]);
        assert_eq!(shipped(&missed), (Mechanism::EntryMissed, Cause::Start, Some(ENTRY + 2)));
    }

    /// Bar (2) on the shipped configuration (E2.12): every failure the classes
    /// do not explain stays Other, each criterion failing alone.
    #[test]
    fn the_shipped_line_leaves_every_other_failure_other() {
        use vigil_core::state::PersonState::{InBathroom, OutOfView, Standing, Walking};
        let out_at = |g: usize| move |i: usize| if i < g { Walking } else { OutOfView };
        let never_in = |i: usize| if i < ENTRY + 5 { Walking } else { OutOfView };
        let other_start = (Mechanism::Other, Cause::Start, None);
        // (a) The last track taken for the resident was never paired with anyone (a figure nobody stands at).
        let phantom = shipped_visit(FRAMES, |i| if i < ENTRY { vec![(9, true, Some([0.5, 1.2]))] } else { vec![] }, out_at(ENTRY + 2), never_in, &[]);
        assert_eq!(shipped(&phantom), other_start, "a phantom's last sighting is not her own track's");
        // (b) Her own track last placed 0.9 m from the door zone: the gone rule's InBathroom, not N-44's entry.
        let near = shipped_visit(FRAMES, own_track_last_at([3.1, 3.0]), out_at(ENTRY + 2), never_in, &[]);
        assert_eq!(shipped(&near), other_start, "within bathroom_door_m");
        // (c) OutOfView called 1.2 s after the entry, past the entry window (1.1 s).
        let slow = shipped_visit(FRAMES, own_track_last_at([2.4, 2.0]), out_at(ENTRY + 6), never_in, &[]);
        assert_eq!(shipped(&slow), other_start, "outside the entry window");
        // (d) The perceiver was already OutOfView before the entry: the gone rule decided earlier.
        let early = shipped_visit(FRAMES, own_track_last_at([2.4, 2.0]), out_at(ENTRY - 3), never_in, &[]);
        assert_eq!(shipped(&early), other_start, "OutOfView before the true entry");
        // (e) A timely start, then the visit ended at 505 by a track paired with no one (first reported in the stay, at the west wall).
        let perceived = |i: usize| if i < ENTRY + 3 { Walking } else if i < 505 { InBathroom } else { Standing };
        let confirmed = |i: usize| if i < ENTRY + 5 { Walking } else if i < 505 { InBathroom } else { Standing };
        let nobody = shipped_visit(500, |i| if i < 501 { vec![] } else { vec![(9, true, Some([0.5, 1.2]))] }, perceived, confirmed, &[]);
        assert_eq!(shipped(&nobody), (Mechanism::Other, Cause::End, Some(505)));
        // (f) A timely start and no end inside the stay; and an end after an alarm of the visit.
        let held = shipped_visit(FRAMES, |_| vec![], |i| if i < ENTRY + 3 { Walking } else { InBathroom }, |i| if i < ENTRY + 5 { Walking } else { InBathroom }, &[]);
        assert_eq!(shipped(&held), (Mechanism::Other, Cause::End, None));
        let alarmed = shipped_visit(500, |i| if i < 500 { vec![] } else { vec![(7, i > 500, Some([3.7, 3.5]))] }, perceived, confirmed, &[400]);
        assert_eq!(shipped(&alarmed), (Mechanism::Other, Cause::End, Some(505)), "the visit raised its alarm before it ended");
    }

    /// Bar (2) on the shipped configuration (E2.12): a start more than
    /// `EF_LATE_AFTER_S` late classes the visit by its start, even when a
    /// split ends the visit later; the same visit with a timely start is the
    /// split.
    #[test]
    fn the_shipped_line_classes_a_start_too_late_by_its_start_before_its_end() {
        use vigil_core::state::PersonState::{InBathroom, OutOfView, Standing, Walking};
        let tracks = |i: usize| match i {
            _ if i < ENTRY => own_track_last_at([2.4, 2.0])(i),
            _ if i < 700 => vec![],
            _ => vec![(7, i > 700, Some([3.7, 3.5]))],
        };
        let perceived = |i: usize| if i < ENTRY + 2 { Walking } else if i < 705 { OutOfView } else { Standing };
        // InBathroom first confirmed at frame 660 (130 s after the entry), the visit ended at 705.
        let late = |i: usize| if i < ENTRY + 5 { Walking } else if i < ENTRY + 650 { OutOfView } else if i < 705 { InBathroom } else { Standing };
        let v = shipped_visit(700, tracks, perceived, late, &[]);
        assert_eq!(shipped(&v), (Mechanism::EntryMissed, Cause::Start, Some(ENTRY + 2)));
        let timely = |i: usize| if i < ENTRY + 5 { Walking } else if i < 705 { InBathroom } else { Standing };
        let v = shipped_visit(700, tracks, perceived, timely, &[]);
        assert_eq!(shipped(&v), (Mechanism::Split, Cause::End, Some(705)));
        assert!(classify_shipped(&v.views[..999], &v.t, &v.perceived, &v.confirmed, &v.raised, ENTRY, EXIT, 1.0, &door).is_err(), "lengths that differ: refused");
        assert!(classify_shipped(&v.views, &v.t, &v.perceived, &v.confirmed, &v.raised, EXIT, ENTRY, 1.0, &door).is_err(), "an empty stay: refused");
    }

    /// `entry_missed` is `entry_conditions`' verdict on every entry case of the
    /// shipped-line tests, and each case meets or fails exactly the conditions
    /// it was built for: N-44's entry meets S1-S3; a phantom's last sighting
    /// fails S3 (never paired), one 0.9 m from the door zone fails S3 (within
    /// `bathroom_door_m`), OutOfView past the entry window fails S2, and
    /// OutOfView before the entry fails S1.
    #[test]
    fn entry_conditions_name_the_condition_each_entry_case_fails() {
        use vigil_core::state::PersonState::{OutOfView, Walking};
        let out_at = |g: usize| move |i: usize| if i < g { Walking } else { OutOfView };
        let never_in = |i: usize| if i < ENTRY + 5 { Walking } else { OutOfView };
        let door_m = vigil_perception::state::BATHROOM_DOOR_M;
        let cases = [
            ("N-44's entry", shipped_visit(FRAMES, own_track_last_at([2.4, 2.0]), out_at(ENTRY + 2), never_in, &[]), [true, true, true]),
            ("a phantom", shipped_visit(FRAMES, |i| if i < ENTRY { vec![(9, true, Some([0.5, 1.2]))] } else { vec![] }, out_at(ENTRY + 2), never_in, &[]), [true, true, false]),
            ("0.9 m from the zone", shipped_visit(FRAMES, own_track_last_at([3.1, 3.0]), out_at(ENTRY + 2), never_in, &[]), [true, true, false]),
            ("past the window", shipped_visit(FRAMES, own_track_last_at([2.4, 2.0]), out_at(ENTRY + 6), never_in, &[]), [true, false, true]),
            ("before the entry", shipped_visit(FRAMES, own_track_last_at([2.4, 2.0]), out_at(ENTRY - 3), never_in, &[]), [false, true, true]),
        ];
        for (name, v, expected) in &cases {
            let c = entry_conditions(&v.views, &v.t, &v.perceived, ENTRY, door_m, &door);
            assert_eq!([c.s1, c.s2, c.s3], *expected, "{name}: {c:?}");
            assert_eq!(entry_missed(&v.views, &v.t, &v.perceived, ENTRY, door_m, &door), c.holds(), "{name}: the verdict is entry_conditions'");
        }
        let c = entry_conditions(&cases[0].1.views, &cases[0].1.t, &cases[0].1.perceived, ENTRY, door_m, &door);
        assert_eq!(c.holds(), Some(ENTRY + 2));
        assert_eq!(c.last_sighting.map(|l| (l.0, l.1, l.4)), Some((ENTRY - 1, 0, Some(true))), "her own track, last paired the frame before");
        let phantom = entry_conditions(&cases[1].1.views, &cases[1].1.t, &cases[1].1.perceived, ENTRY, door_m, &door);
        assert_eq!(phantom.last_sighting.map(|l| l.4), Some(None), "never paired");
        let near = entry_conditions(&cases[2].1.views, &cases[2].1.t, &cases[2].1.perceived, ENTRY, door_m, &door);
        assert!(near.last_sighting.is_some_and(|l| l.3 <= door_m && l.4 == Some(true)));
        assert!(!entry_conditions(&cases[0].1.views, &cases[0].1.t, &cases[0].1.perceived, 0, door_m, &door).s1, "no frame before the entry");
    }
}
