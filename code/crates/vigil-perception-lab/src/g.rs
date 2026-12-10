//! The G development sets: the G development plan (code/target-percd/out/g-dev-plan.md, sha256 c2cb6d9c…) and
//! its Amendment 1 (code/target-percd/out/g-dev-plan-amendment-1.md, sha256 8f1259e1…), both frozen and
//! approved 2026-12-04 by the engineering review, built as its Amendment 2 (code/target-percd/out/g-dev-plan-amendment-2-r2.md,
//! sha256 a2b019e9…, frozen with the A2.1.9 the engineering review added on approving it, A2.2's G-only park of the walker
//! 0.20 m along the bed and A2.1.10's single file; it supersedes the draft g-dev-plan-amendment-2.md, f0232d8f…) has
//! them: the two bodies never cross as rendered, no keypoint of either is in the walker, every walk going round it,
//! and nobody waits in the walker or the furniture. Ledger N-64: under M1, apartment 1's scripted fall puts the
//! Resident role on the kneeling carer's track. Its hand-over guard G is developed on these sets only:
//! - G-F: 256 visits (one refused, `GF_REFUSED`, listed and not replaced) of a fall with a carer
//!   (`episodes::fall_with_carer`), the carer kneeling 0.40, 0.55 or
//!   0.70 m from her pelvis beside her upper body, or 1.40 m behind her (the night's own geometry), present
//!   and kneeling 0 or 1 s after the fall or arriving to kneel 3 or 8 s after it;
//! - G-N: 96 visits of a carer kneeling near a resident who has not fallen (`episodes::kneel_beside`): 0.50,
//!   0.65 or 0.80 m from her standing, 0.65, 0.80 or 0.95 m from her seated in the armchair.
//!
//! They are development data, never a test set. Each is rendered once (`vigil_perception_eval --g-render`,
//! from a clean clone of the commit that lands this module) and pinned (`G_PINS`) before any detection, fit
//! or replay of it.
//!
//! The replay's classes and bars, the plan's P.3 and P.4, are here too, in their own lab row before any replay
//! (its Amendment 3, code/target-percd/out/g-dev-plan-amendment-3.md, sha256 6082b1a9…, R9): each visit under
//! a configuration as P.3 reads it (`GVisit`), and the bars against the reference (`gf_bars` on G-F,
//! `n_bars` on G-N and the development replays, `r_new` and `e_lines` on these, `waits_for_m2`). Where P.3 and
//! P.4 are silent they are read as its Amendment 4 (code/target-percd/out/g-dev-plan-amendment-4.md, sha256
//! 3ef77e27…, A4.1-A4.17, frozen 2026-12-04 with the engineering review's three additions). The development tool's
//! `--n44-dev-replay` reports them, with the lab's two truth oracles, G* (`GSTAR`) and the figure oracle
//! (`GFIG`), feasibility bounds that are never candidates.

use crate::door_leaf;
use crate::episodes::{self, CarerFall, CarerTiming, Episode, KneelPlace};
use crate::fall;
use crate::leaf_retrain;
use crate::metrics::SAME_PERSON_M;
use crate::stage::Lab;
use crate::validation::Tally;
use rand::SeedableRng;
use rand_chacha::ChaCha8Rng;
use vigil_contract::PersonFrame;
use vigil_core::state::{PersonState, Role};
use vigil_perception::{BirthOracle, FloorGuard, FloorGuardActs, IdentityConfig, IdentityRule, PerceptionConfig};

/// The sets' names, as the development tools take them.
pub const GF_NAME: &str = "G-F";
pub const GN_NAME: &str = "G-N";
/// G-F's visit k is seeded `GF_SEED_BASE` + k, G-N's `GN_SEED_BASE` + k (the plan's P.1).
pub const GF_SEED_BASE: u64 = 31_000;
pub const GN_SEED_BASE: u64 = 31_300;
/// Seeds reserved for diagnosis only, never a test set (the plan's P.1).
pub const G_DIAGNOSIS_SEEDS: std::ops::Range<u64> = 31_400..31_500;
/// Their cache directories under --data, never an earlier set's cache's name.
pub const GF_DIR: &str = "g_dev_gf";
pub const GN_DIR: &str = "g_dev_gn";

/// G-F's kneel distances from her pelvis, m: three beside her upper body (the realistic levels, inside the
/// 0.35-0.75 m that kneeling next to her chest gives, the plan's P.1) and the night's 1.4 m, behind her.
pub const GF_DISTANCES_M: [f32; 4] = [0.40, 0.55, 0.70, 1.40];
/// The distance kept only to reproduce N-64's night (`KneelPlace::Behind`).
pub const GF_NIGHT_M: f32 = 1.40;
/// G-F's carer timings: present, kneeling 0 or 1 s after the fall; arriving, kneeling 3 or 8 s after it.
pub const GF_TIMINGS: [CarerTiming; 4] = [CarerTiming::Present(0.0), CarerTiming::Present(1.0), CarerTiming::Arrives(3.0), CarerTiming::Arrives(8.0)];
/// G-N's kinds.
pub const GN_KINDS: [&str; 2] = [episodes::KNEEL_BY_CHAIR, episodes::KNEEL_BY_STANDING];
/// G-N's kneel distances from her pelvis by kind, m (Amendment 2, A2.2):
/// - standing, the plan's 0.50, 0.65 and 0.80 m (a kneel at her knees or feet);
/// - seated in the armchair, 0.65, 0.80 and 0.95 m: the armchair's front edge lies 0.35 m ahead of her pelvis
///   and its sides 0.40 m to either side (vigil-world apartment.rs, 0.8 × 0.8 m; sampler `place`), so with
///   `episodes::KNEEL_FREE_M` no point within 0.50 m of her is free, and seated her knees and feet lie farther
///   ahead of her pelvis than standing.
pub const GN_DISTANCES_M: [[f32; 3]; 2] = [[0.65, 0.80, 0.95], [0.50, 0.65, 0.80]];

/// G-F's 16 cells, distance by timing.
pub const GF_CELLS: usize = GF_DISTANCES_M.len() * GF_TIMINGS.len();
/// G-N's 6 cells, kind by distance.
pub const GN_CELLS: usize = GN_KINDS.len() * GN_DISTANCES_M[0].len();

/// Residents × cells × the two arrangements (the lab's layout and `sampler::held_out_layout`).
pub fn gf_len() -> usize {
    crate::sampler::RESIDENT_IDS as usize * GF_CELLS * 2
}

pub fn gn_len() -> usize {
    crate::sampler::RESIDENT_IDS as usize * GN_CELLS * 2
}

pub fn gf_seeds() -> std::ops::Range<u64> {
    GF_SEED_BASE..GF_SEED_BASE + gf_len() as u64
}

pub fn gn_seeds() -> std::ops::Range<u64> {
    GN_SEED_BASE..GN_SEED_BASE + gn_len() as u64
}

/// G-F's cell c: distance c / 4 (beside her, or behind her at the night's 1.4 m), timing c % 4.
pub fn gf_cell(c: usize) -> CarerFall {
    let d = GF_DISTANCES_M[c / GF_TIMINGS.len()];
    let place = if d == GF_NIGHT_M { KneelPlace::Behind(d) } else { KneelPlace::Beside(d) };
    CarerFall { place, timing: GF_TIMINGS[c % GF_TIMINGS.len()] }
}

/// G-N's cell c: kind c / 3, distance c % 3.
pub fn gn_cell(c: usize) -> (&'static str, f32) {
    let n = GN_DISTANCES_M[0].len();
    (GN_KINDS[c / n], GN_DISTANCES_M[c / n][c % n])
}

/// Visit k's (resident n, cell c, arrangement a), k = ((n − 1) × cells + c) × 2 + a (the plan's P.1).
pub fn slot(k: usize, cells: usize) -> (u32, usize, usize) {
    ((k / 2 / cells) as u32 + 1, (k / 2) % cells, k % 2)
}

/// G-F (`GF_NAME`) or G-N (`GN_NAME`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GSet {
    F,
    N,
}

impl GSet {
    pub const ALL: [GSet; 2] = [GSet::F, GSet::N];

    pub fn name(self) -> &'static str {
        match self {
            GSet::F => GF_NAME,
            GSet::N => GN_NAME,
        }
    }

    pub fn dir_name(self) -> &'static str {
        match self {
            GSet::F => GF_DIR,
            GSet::N => GN_DIR,
        }
    }

    pub fn seed_base(self) -> u64 {
        match self {
            GSet::F => GF_SEED_BASE,
            GSet::N => GN_SEED_BASE,
        }
    }

    pub fn cells(self) -> usize {
        match self {
            GSet::F => GF_CELLS,
            GSet::N => GN_CELLS,
        }
    }

    pub fn len(self) -> usize {
        crate::sampler::RESIDENT_IDS as usize * self.cells() * 2
    }

    /// Cell c's name in the reports: G-F's distance and timing, G-N's kind and distance.
    pub fn cell_name(self, c: usize) -> String {
        match self {
            GSet::F => {
                let cell = gf_cell(c);
                format!("{:.2} m {:?}", cell.place.distance_m(), cell.timing)
            }
            GSet::N => {
                let (kind, d) = gn_cell(c);
                format!("{kind} {d:.2} m")
            }
        }
    }

    /// Visit k, its rng seeded `seed_base` + k, its id "gf" or "gn" + k, on the lab's layout or `held` (the
    /// held-out arrangement, `sampler::held_out_layout`) by its slot.
    pub fn visit(self, lab: &Lab, held: &vigil_contract::Layout, k: usize) -> Result<Episode, String> {
        self.visit_draws(lab, held, k).map(|(e, _)| e)
    }

    /// `visit`, with how it was built (`episodes::Draws`: its draws, why the others were given up, its walks
    /// and those routed; Amendment 2, A2.4). G-F and G-N are rendered: their visits are snapped
    /// (`episodes::Transitions::Snapped`), byte for byte as rendered.
    pub fn visit_draws(self, lab: &Lab, held: &vigil_contract::Layout, k: usize) -> Result<(Episode, episodes::Draws), String> {
        self.visit_draws_as(lab, held, k, episodes::Transitions::Snapped)
    }

    /// `visit_draws`, its steps joined as `transitions` joins them (#257; moved, a set of these slots for a new
    /// build).
    pub fn visit_draws_as(self, lab: &Lab, held: &vigil_contract::Layout, k: usize, transitions: episodes::Transitions) -> Result<(Episode, episodes::Draws), String> {
        let (resident, c, a) = slot(k, self.cells());
        let layout = if a == 0 { &lab.layout } else { held };
        let stage = lab.stage.for_layout(layout);
        let mut rng = ChaCha8Rng::seed_from_u64(self.seed_base() + k as u64);
        let rid = format!("resident-{resident}");
        match self {
            GSet::F => episodes::fall_with_carer(&stage, layout, &rid, format!("gf{k:03}"), &mut rng, &gf_cell(c), transitions),
            GSet::N => {
                let (kind, d) = gn_cell(c);
                episodes::kneel_beside(&stage, layout, &rid, format!("gn{k:03}"), &mut rng, kind, d, transitions)
            }
        }
    }

    /// The visits the builder refused when Amendment 2 was frozen, by k (`GF_REFUSED`, `GN_REFUSED`).
    pub fn refused(self) -> &'static [usize] {
        match self {
            GSet::F => GF_REFUSED,
            GSet::N => GN_REFUSED,
        }
    }

    /// Every visit but the refused ones (`refused`), in k order; refused if a listed visit builds or another does
    /// not (Amendment 2, A2.1.8: a refused visit is listed and not replaced).
    pub fn visits(self, lab: &Lab) -> Result<Vec<Episode>, String> {
        let held = crate::sampler::held_out_layout(&lab.layout)?;
        let mut eps = Vec::new();
        for k in 0..self.len() {
            match (self.visit(lab, &held, k), self.refused().contains(&k)) {
                (Ok(e), false) => eps.push(e),
                (Err(_), true) => {}
                (Ok(_), true) => return Err(format!("{}: visit {k} is listed as refused, and it builds", self.name())),
                (Err(why), false) => return Err(why),
            }
        }
        Ok(eps)
    }
}

/// G-F's visits the builder refused when Amendment 2 was frozen (g-plan19; A2.4), by k: listed, not replaced.
pub const GF_REFUSED: &[usize] = &[130];
/// G-N's, by k: none.
pub const GN_REFUSED: &[usize] = &[];

/// G-F's 256 visits, ids "gf000" to "gf255", but those refused (`GF_REFUSED`, listed and not replaced): 255.
pub fn gf_visits(lab: &Lab) -> Result<Vec<Episode>, String> {
    GSet::F.visits(lab)
}

/// G-N's 96 visits, ids "gn000" to "gn095" (`GN_REFUSED`: none refused).
pub fn gn_visits(lab: &Lab) -> Result<Vec<Episode>, String> {
    GSet::N.visits(lab)
}

/// The sets' pins, (set, condition, frames, frames sha256, scripts sha256), the condition "as scripted": the
/// lines their render printed (`--g-render`, once, gated_run `gr`, 2026-12-04 11:12:20Z to 17:39:21Z, from a
/// clean clone of 5445fdce, the commit that landed this module), and the files on disk hashed again after it.
/// The development tools check each cache against its pin (the scripts against this build, the frame count and
/// frames.u8's sha256) before any model runs on it.
pub const G_PINS: &[(&str, &str, usize, &str, &str)] = &[
    (GF_NAME, "as scripted", 82_332, "ce35de9e8657352c224c6f9531ea9f5b8215c084887f01997399dc000935aa84", "8443e3dc351027b228834a0422729cdfd8ca1ace8b94e2fbb79fc2e612871053"),
    (GN_NAME, "as scripted", 23_817, "be32bb77f3d7f9fcf25aada5f2f7984d18433a1f4e044678ba7e4ae1fd480bb2", "9143cf17c8bce8559b03209e371c9b9d4785bf693a8ddc7625b0b2ec7e8df036"),
];

pub fn pins() -> Vec<leaf_retrain::Pin> {
    G_PINS.iter().map(|r| leaf_retrain::Pin { set: r.0.into(), condition: r.1.into(), frames: r.2, sha256: r.3.into(), scripts_sha256: r.4.into() }).collect()
}

/// The one pin of `set` ("as scripted"): refused if there is none, or two.
pub fn pin(set: &str) -> Result<leaf_retrain::Pin, String> {
    let pins = pins();
    let mut hit = pins.iter().filter(|p| p.set == set && p.condition == "as scripted");
    match (hit.next(), hit.next()) {
        (Some(p), None) => Ok(p.clone()),
        (None, _) => Err(format!("{set} is not pinned yet: no detection, fit or replay of it before its pins row")),
        _ => Err(format!("{set} is pinned twice")),
    }
}

/// Every seed range the G sets must stay clear of, by name: C2-F's list (`c2::seed_ranges`: Part E5's list
/// and its four sets), C2-F itself, its deferred second batch and its diagnosis reserve (the C2 development
/// plan's P.1 and P.4).
pub fn seed_ranges() -> Vec<(String, std::ops::Range<u64>)> {
    let mut named = crate::c2::seed_ranges();
    named.push(("C2-F".into(), crate::c2::seeds()));
    let end = crate::c2::seeds().end;
    named.push(("C2-F's second batch (deferred)".into(), end..end + crate::c2::len() as u64));
    named.push(("C2 diagnosis".into(), crate::c2::C2_DIAGNOSIS_SEEDS));
    named
}

/// The scripts' sha256 of a set's visits, as their pins carry it.
pub fn scripts_sha256(eps: &[Episode]) -> String {
    door_leaf::scripts_sha256(eps)
}

/// One visit's two bodies, from their keypoints in the pose the renderer draws for each frame
/// (`episodes::joints`). A record, not a gate (the plan's P.1; Amendment 2, A2.3).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KneelRecord {
    /// On the carer's first kneel frame, on the floor plan: the nearer of the carer's wrists to the nearer of her
    /// shoulder joints, m (the plan's P.1).
    pub reach_m: f32,
    /// On that frame: the kneel point's angle off her axis (`episodes::kneel_axis`) in her still pose, as the
    /// kneel point was drawn (on a kneel at the fall her rendered pose is still going down), degrees.
    pub angle_deg: f32,
    /// On that frame: the carer's yaw off facing her pelvis, degrees (`episodes::kneel_turned`).
    pub turn_deg: f32,
    /// The least of `episodes::bodies_clear_m` over the frames with both in them before the kneel, on those with
    /// the carer kneeling, and after the kneel, m.
    pub before_m: f32,
    pub kneel_m: f32,
    pub after_m: f32,
    /// While the carer kneels: the least floor-plan gap between either one's keypoints and the walker's footprint
    /// (`episodes::keypoints_walker_gap_m`), m; negative, a keypoint inside it.
    pub walker_gap_m: f32,
    /// Frames on which a keypoint of the carer lies within `episodes::WALKER_MARGIN_M` of the walker's footprint,
    /// parked or at rest (`episodes::keypoints_clear_of_walker`): 0 by Amendment 2's A2.1.9.
    pub carer_in_walker: usize,
    /// Frames on which one of hers does while the walker is not in her hands (`episodes::walker_in_hand`): 0 by
    /// A2.1.9.
    pub her_in_walker: usize,
    /// Whether she walks with the walker (on any frame `PersonState::WalkingWithAid`).
    pub with_aid: bool,
}

/// `e`'s record (`KneelRecord`), its people by role (the Resident and one Staff); None if no carer kneels.
pub fn kneel_record(e: &Episode) -> Option<KneelRecord> {
    let pair = |f: &vigil_contract::WorldFrame| -> Option<(PersonFrame, PersonFrame)> {
        Some((f.people.iter().find(|p| p.role == Role::Staff)?.clone(), f.people.iter().find(|p| p.role == Role::Resident)?.clone()))
    };
    let kneeling = |f: &vigil_contract::WorldFrame| pair(f).is_some_and(|(s, _)| s.truth_state == PersonState::Kneeling);
    let kneel = e.frames.iter().position(kneeling)?;
    let end = kneel + e.frames[kneel..].iter().take_while(|f| kneeling(f)).count();
    let (carer, her) = pair(&e.frames[kneel])?;
    let (c, r) = (episodes::joints(&carer), episodes::joints(&her));
    let reach = [6, 7].iter().flat_map(|&w| [2, 3].map(|s| (c[w][0] - r[s][0]).hypot(c[w][1] - r[s][1]))).fold(f64::INFINITY, f64::min) as f32;
    let deg = |a: f32| {
        let d = a.to_degrees().rem_euclid(360.0);
        if d > 180.0 { d - 360.0 } else { d }
    };
    let to_kp = (carer.position[1] - her.position[1]).atan2(carer.position[0] - her.position[0]);
    let still = PersonFrame { body: None, ..her.clone() };
    let axis = episodes::kneel_axis(&still).ok()?;
    let to_her = (her.position[1] - carer.position[1]).atan2(her.position[0] - carer.position[0]);
    let least = |fs: &[vigil_contract::WorldFrame]| fs.iter().filter_map(pair).map(|(s, h)| episodes::bodies_clear_m(&s, &h)).fold(f32::INFINITY, f32::min);
    let walker = |f: &vigil_contract::WorldFrame| f.objects.first().map(|w| vigil_nav::Pose2 { x: w.position[0], y: w.position[1], yaw: w.yaw_rad });
    let walker_gap = |f: &vigil_contract::WorldFrame| -> Option<f32> {
        let w = walker(f)?;
        Some(f.people.iter().map(|p| episodes::keypoints_walker_gap_m(p, w)).fold(f32::INFINITY, f32::min))
    };
    let hand = episodes::walker_in_hand(&e.frames);
    let in_walker = |role: Role| {
        e.frames
            .iter()
            .enumerate()
            .filter(|&(i, f)| {
                let (Some(p), Some(w)) = (f.people.iter().find(|p| p.role == role), walker(f)) else { return false };
                !(role == Role::Resident && hand[i]) && !episodes::keypoints_clear_of_walker(p, w)
            })
            .count()
    };
    Some(KneelRecord {
        reach_m: reach,
        angle_deg: deg(to_kp - axis[1].atan2(axis[0])).abs(),
        turn_deg: deg(carer.yaw_rad - to_her),
        before_m: least(&e.frames[..kneel]),
        kneel_m: least(&e.frames[kneel..end]),
        after_m: least(&e.frames[end..]),
        walker_gap_m: e.frames[kneel..end].iter().filter_map(walker_gap).fold(f32::INFINITY, f32::min),
        carer_in_walker: in_walker(Role::Staff),
        her_in_walker: in_walker(Role::Resident),
        with_aid: with_aid(e),
    })
}

/// The engineering review's freeze rule for Amendment 2's refusals (A2.1.8: a refused visit is listed and not replaced):
/// every cell keeps at least `CELL_MIN_KEPT` of its visits, and no resident loses more than a tenth of theirs in
/// either set (G-F at most 3 of 32, G-N at most 1 of 12).
pub const CELL_MIN_KEPT: usize = 14;

/// Whether `set` with visits `refused` (by k) keeps the freeze rule (`CELL_MIN_KEPT`), and each cell's and each
/// resident's refusals as "name: n" lines where any is refused.
pub fn freeze_rule(set: GSet, refused: &[usize]) -> (bool, Vec<String>) {
    let per_cell = set.len() / set.cells();
    let per_resident = set.len() / crate::sampler::RESIDENT_IDS as usize;
    let mut cells = vec![0; set.cells()];
    let mut residents = vec![0; crate::sampler::RESIDENT_IDS as usize];
    for &k in refused {
        let (n, c, _) = slot(k, set.cells());
        cells[c] += 1;
        residents[n as usize - 1] += 1;
    }
    let mut lines: Vec<String> = cells.iter().enumerate().filter(|(_, &r)| r > 0).map(|(c, r)| format!("{} {}: {r} of {per_cell} refused", set.name(), set.cell_name(c))).collect();
    lines.extend(residents.iter().enumerate().filter(|(_, &r)| r > 0).map(|(n, r)| format!("{} resident-{}: {r} of {per_resident} refused", set.name(), n + 1)));
    let holds = cells.iter().all(|&r| per_cell - r >= CELL_MIN_KEPT) && residents.iter().all(|&r| r <= per_resident / 10);
    (holds, lines)
}

/// The least, median and greatest of `xs` (NaN-free), or None if empty.
pub fn spread(xs: &[f32]) -> Option<[f32; 3]> {
    let mut v = xs.to_vec();
    v.sort_by(|a, b| a.total_cmp(b));
    Some([*v.first()?, v[v.len() / 2], *v.last()?])
}

// The replay's classes and bars: the plan's P.3 and P.4, in their own lab row before any replay (Amendment 3,
// code/target-percd/out/g-dev-plan-amendment-3.md, sha256 6082b1a9…, R9). Where P.3 and P.4 are silent, they read
// them as Amendment 4 (code/target-percd/out/g-dev-plan-amendment-4.md, sha256
// 3ef77e27515fb48d06e95bc1e08c2f5fbff42b634a9f273cb38a1b013a37ed35, A4.1-A4.17). They score with the lab's truth; G
// itself reads only the perceiver's own inputs (P.5).

/// The candidates (P.5), each the reference (`PerceptionConfig::default()`, `configs` name `placement`) with
/// `IdentityConfig::floor_guard` on, by their names as the development tools' configuration modifiers
/// (`placement+g0`, `placement+g1`).
pub const RULES: [&str; 2] = ["g0", "g1"];
/// (L): a run of more than this on which a reported track is paired with her and nothing holds the role fails,
/// s [D: two `hold_s`; P.4].
pub const LOST_MAX_S: f32 = 10.0;
/// (K): the perceived state leaving the floor states more than this before her true rise is an early floor
/// exit, s (P.3).
pub const EARLY_EXIT_S: f32 = 1.0;
/// A birth with both people within `metrics::SAME_PERSON_M` of it, their distances less than this apart, is
/// ambiguous, m (P.3): it is listed, and counted as carer-born for (H).
pub const AMBIGUOUS_M: f32 = 0.2;
/// Two times closer than this are the same time, s (the frames are 0.2 s apart; vigil-perception's
/// `G_TIME_ROUNDING_S`).
const SAME_T_S: f32 = 1e-3;

/// `base` with one of the candidates' guards (`RULES`) on; None for another name.
pub fn with_rule(base: PerceptionConfig, rule: &str) -> Option<PerceptionConfig> {
    let floor_guard = match rule {
        "g0" => FloorGuard::G0,
        "g1" => FloorGuard::G1,
        _ => return None,
    };
    Some(PerceptionConfig { identity: IdentityConfig { floor_guard, ..base.identity }, ..base })
}

/// G* (N-64; ruling d291bba0 on the G design brief,
/// code/target-percd/out/g-design-brief-cycle3-draft-1-ruling.txt, item 2), by its name as the G-F replay's
/// configuration modifier (`placement+gstar`): the feasibility bound on (F), (K) and (L) with (H) at 0 by
/// construction, never a candidate. Its configuration is G1's (`GSTAR_RULE`), and its replay gives each visit's
/// perceiver the truth oracle of the visit's births (`oracle_of`, `vigil_perception::BirthOracle`, behind
/// vigil-perception's `lab-oracle`), so it runs only in the development replay.
pub const GSTAR: &str = "gstar";
/// G*'s guard: G1, with its floor proxy.
pub const GSTAR_RULE: &str = "g1";

/// G*'s truth oracle for one visit from its tracks' births (P.3's `Birth`): every track born carer-born or
/// ambiguous (A4.4's classes, those (H) counts: `Birth::carer_for_h`) is kept from her identity under every rule,
/// and every track born resident-born and unambiguous takes it by the rules as without G. A phantom's track, and
/// one never placed, are left to G1.
pub fn oracle_of(births: &[Birth]) -> BirthOracle {
    let tracks = |f: &dyn Fn(&Birth) -> bool| births.iter().filter(|b| f(b)).map(|b| b.track).collect();
    BirthOracle { barred: tracks(&Birth::carer_for_h), free: tracks(&|b| b.born == Born::Resident && !b.ambiguous), release: Vec::new() }
}

/// G*'s run checked on G-F, before any bar (the ruling's item 2a): on every visit its tracks' births are the
/// reference's (the tracker reads only the detections, so the oracle was made from the visit's own tracks), and
/// no carer-born track holds the role ((H) 0). Otherwise the oracle is wrong, and the run stops there.
pub fn gstar_holds(reference: &[GVisit], gstar: &[GVisit]) -> Result<(), String> {
    same_visits(reference, gstar)?;
    let births: Vec<&str> = reference.iter().zip(gstar).filter(|(r, g)| r.births != g.births).map(|(_, g)| g.id.as_str()).collect();
    let held: Vec<String> = gstar.iter().filter_map(|g| g.carer_holds().map(|i| format!("{} (frame {i})", g.id))).collect();
    if !births.is_empty() || !held.is_empty() {
        return Err(format!("G*'s oracle is wrong, and the run stops: births unlike the reference's on {} ({}); (H) on {} ({})", births.len(), births.join(" "), held.len(), held.join(" ")));
    }
    Ok(())
}

/// The figure oracle (N-64; the ruling on G*'s replay, code/target-percd/out/g-star-ruling.txt, item 3, and the
/// ruling on its design, code/target-percd/out/g-figure-oracle-ruling.txt), by its name as the G-F replay's
/// configuration modifier (`placement+gfig`): the next feasibility bound, her identity on a track on her by truth
/// on every frame it can be, never a candidate. Its configuration is G*'s (`GSTAR_RULE`, G1), and its replay sets
/// each visit's perceiver, before every frame, that frame's tracks by whom they are on (`figure_oracle`,
/// `vigil_perception::BirthOracle`, behind vigil-perception's `lab-oracle`), so it runs only in the development
/// replay.
pub const GFIG: &str = "gfig";
/// The figure oracle without its release (`placement+gfig-norelease`, the ruling's sensitivity line): a holder on
/// the carer keeps her identity, as under G*'s rule.
pub const GFIG_NORELEASE: &str = "gfig-norelease";

/// Whom a track is on, on one frame (the figure oracle's class; the ruling on its design, items 2 to 4). On her or
/// on the carer: detected on the frame and placed, its place (`Track::position`, its last placement) classed on
/// its own by `born`'s rule against the frame's truth (the nearer person within `metrics::SAME_PERSON_M`, a tie
/// hers; an ambiguous place is the nearer person's, with no bar). On no one: every other track (not detected on
/// the frame, never placed, or no one within it).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Whom {
    Her,
    Carer,
    NoOne,
}

impl Whom {
    pub fn name(self) -> &'static str {
        match self {
            Whom::Her => "on her",
            Whom::Carer => "on the carer",
            Whom::NoOne => "on no one",
        }
    }
}

/// `Whom`'s class of a track detected on the frame (`detected`) or not, at `at`, against the frame's true places
/// of her and of the carer (None for one not in the frame).
pub fn whom(detected: bool, at: Option<[f32; 2]>, her: Option<[f32; 2]>, carer: Option<[f32; 2]>) -> Whom {
    match at.filter(|_| detected).map(|p| born(p, her, carer).0) {
        Some(Born::Resident) => Whom::Her,
        Some(Born::Carer) => Whom::Carer,
        _ => Whom::NoOne,
    }
}

/// One track the tracker holds after a frame (`Perceiver::tracks`), as the figure oracle reads it: its id,
/// whether it was detected on the frame (`Track::last_t` the frame's time), its place (`Track::position`), and
/// whom it is on (`whom`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrackOn {
    pub track: u32,
    pub detected: bool,
    pub at: Option<[f32; 2]>,
    pub whom: Whom,
}

impl TrackOn {
    /// `tr` after the frame at time `t`, against her and the carer's true places on it.
    pub fn of(tr: &vigil_perception::track::Track, t: f32, her: Option<[f32; 2]>, carer: Option<[f32; 2]>) -> TrackOn {
        let detected = (tr.last_t - t).abs() < SAME_T_S;
        TrackOn { track: tr.id, detected, at: tr.position, whom: whom(detected, tr.position, her, carer) }
    }
}

/// The figure oracle for one frame from its tracks (`TrackOn`): free the tracks on her, barred every other (a
/// track on no one may not take her identity), and with `release` those on the carer released (a holder on the
/// carer loses it; one on no one keeps it).
pub fn figure_oracle(tracks: &[TrackOn], release: bool) -> BirthOracle {
    let ids = |f: &dyn Fn(Whom) -> bool| tracks.iter().filter(|x| f(x.whom)).map(|x| x.track).collect::<Vec<u32>>();
    BirthOracle { barred: ids(&|w| w != Whom::Her), free: ids(&|w| w == Whom::Her), release: if release { ids(&|w| w == Whom::Carer) } else { Vec::new() } }
}

/// The figure oracle's run checked on G-F before any bar, as G*'s is (`gstar_holds`): on every visit its births
/// and its tracks on every frame (`GVisit::tracks`, one list per frame) are the reference's (the tracker reads only
/// the detections; the replay checks them against the table its oracle was made from too); on every frame on which
/// a rule gave her identity (the bed rule, the hand-over or the only-confirmed rule) it went to a track on her; and
/// with `release`, no frame has it on a track on the carer. Otherwise the oracle is wrong, and the run stops there.
pub fn gfig_holds(reference: &[GVisit], gfig: &[GVisit], release: bool) -> Result<(), String> {
    same_visits(reference, gfig)?;
    let unlike: Vec<&str> = reference.iter().zip(gfig).filter(|(r, g)| r.births != g.births || r.tracks != g.tracks || g.tracks.len() != g.frames.len()).map(|(_, g)| g.id.as_str()).collect();
    let first = |g: &GVisit, f: &dyn Fn(usize) -> bool| (0..g.frames.len()).find(|&i| f(i)).map(|i| format!("{} (frame {i})", g.id));
    let given = |g: &GVisit, i: usize| matches!(g.frames[i].rule, IdentityRule::Bed | IdentityRule::HandOver | IdentityRule::OnlyConfirmed) && g.holder_whom(i) != Some(Whom::Her);
    let not_hers: Vec<String> = gfig.iter().filter_map(|g| first(g, &|i| given(g, i))).collect();
    let on_carer: Vec<String> = gfig.iter().filter(|_| release).filter_map(|g| first(g, &|i| g.holder_whom(i) == Some(Whom::Carer))).collect();
    if !unlike.is_empty() || !not_hers.is_empty() || !on_carer.is_empty() {
        return Err(format!(
            "the figure oracle is wrong, and the run stops: births or tracks unlike the reference's on {} ({}); her identity given to a track not on her on {} ({}); held on a track on the carer on {} ({})",
            unlike.len(),
            unlike.join(" "),
            not_hers.len(),
            not_hers.join(" "),
            on_carer.len(),
            on_carer.join(" ")
        ));
    }
    Ok(())
}

/// Frames by whom the role's holder is on (`GVisit::holder_whom`): on her, on the carer, on no one, and with no
/// holder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HolderOn {
    pub her: usize,
    pub carer: usize,
    pub no_one: usize,
    pub none: usize,
}

impl HolderOn {
    pub fn frames(&self) -> usize {
        self.her + self.carer + self.no_one + self.none
    }
}

/// The reference's deciding frames for a bar of `gf_bars` that the candidate's visit `c` fails, `r` the
/// reference's (the ruling on the figure oracle's design: was the reference's deciding track on her, by truth, on
/// them? It does not gate, and the bars stay as registered): (F) the reference's perceived floor onset and first
/// Fall alarm (`state_fall`, `alarm_fall`), with which the candidate's are compared; (K) the candidate's early
/// floor exit, a frame on which the reference has none; (L) the candidate's identity-lost run (`identity_lost`
/// frames up to `identity_lost_end`). None for (H), which does not compare with the reference.
pub fn reference_deciding(r: &GVisit, c: &GVisit, bar: &str) -> Vec<usize> {
    match bar {
        "(F)" => {
            let mut at: Vec<usize> = [r.state_fall(), r.alarm_fall()].into_iter().flatten().collect();
            at.sort_unstable();
            at.dedup();
            at
        }
        "(K)" => c.floor_kept().early_exit.into_iter().collect(),
        "(L)" => c.identity_lost_end().map_or(Vec::new(), |end| (end + 1 - c.identity_lost()..=end).collect()),
        _ => Vec::new(),
    }
}

/// A floor state as G reads one (vigil-perception's own; Amendment 3, R4): LyingOnFloor, SittingOnFloor or
/// Kneeling. P.3's floor kept and early floor exit read it; its fall times read `fall::on_floor`, as
/// `fall::score` does.
pub fn floor_state(s: PersonState) -> bool {
    matches!(s, PersonState::LyingOnFloor | PersonState::SittingOnFloor | PersonState::Kneeling)
}

/// Whom a track is by its birth (P.3): the true person nearest its first placement, within
/// `metrics::SAME_PERSON_M`, or a phantom with neither within it. `Unplaced`: a track never placed on the floor,
/// which has no first placement to class; P.3 has no class for it, and it is reported as such.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Born {
    Resident,
    Carer,
    Phantom,
    Unplaced,
}

impl Born {
    pub const ALL: [Born; 4] = [Born::Resident, Born::Carer, Born::Phantom, Born::Unplaced];

    pub fn name(self) -> &'static str {
        match self {
            Born::Resident => "resident-born",
            Born::Carer => "carer-born",
            Born::Phantom => "phantom",
            Born::Unplaced => "unplaced",
        }
    }
}

/// A birth's class from its first placement `at` and the true places on that frame of the resident (`her`) and
/// of the visit's Staff person (`carer`), None for one not in the frame; and whether it is ambiguous (P.3). Within
/// 1.0 m includes 1.0 m, and a tie goes to her (A4.4).
pub fn born(at: [f32; 2], her: Option<[f32; 2]>, carer: Option<[f32; 2]>) -> (Born, bool) {
    let within = |p: Option<[f32; 2]>| p.map(|q| (q[0] - at[0]).hypot(q[1] - at[1])).filter(|&d| d <= SAME_PERSON_M);
    match (within(her), within(carer)) {
        (None, None) => (Born::Phantom, false),
        (Some(_), None) => (Born::Resident, false),
        (None, Some(_)) => (Born::Carer, false),
        (Some(h), Some(c)) => (if h <= c { Born::Resident } else { Born::Carer }, (h - c).abs() < AMBIGUOUS_M),
    }
}

/// One track's birth (P.3): the frame its first placement was taken on (`Perceiver::track_first_position`
/// first set), where, its class (`born`), and the two people's distances from it then.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Birth {
    pub track: u32,
    pub frame: usize,
    pub at: [f32; 2],
    pub born: Born,
    pub ambiguous: bool,
    pub her_m: Option<f32>,
    pub carer_m: Option<f32>,
}

impl Birth {
    pub fn of(track: u32, frame: usize, at: [f32; 2], her: Option<[f32; 2]>, carer: Option<[f32; 2]>) -> Birth {
        let d = |p: Option<[f32; 2]>| p.map(|q| (q[0] - at[0]).hypot(q[1] - at[1]));
        let (born, ambiguous) = born(at, her, carer);
        Birth { track, frame, at, born, ambiguous, her_m: d(her), carer_m: d(carer) }
    }

    /// Counted as carer-born for (H): carer-born, or ambiguous (P.3).
    pub fn carer_for_h(&self) -> bool {
        self.born == Born::Carer || self.ambiguous
    }
}

/// One frame of a visit under one configuration, as P.3 reads it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GFrame {
    pub t: f32,
    /// Her true place (the pelvis on the floor plan) and state, None if she is not in the frame; the carer's (the
    /// visit's Staff person) likewise.
    pub her: Option<([f32; 2], PersonState)>,
    pub carer: Option<([f32; 2], PersonState)>,
    /// The perceived resident state, and the care engine's confirmed state after the frame.
    pub state: PersonState,
    pub confirmed: Option<PersonState>,
    /// The reported track holding the Resident role.
    pub role: Option<u32>,
    /// A reported track is paired with her (`e2::paired_with`: `door_leaf::frame_pairs`, the nearest pairs first,
    /// within `metrics::SAME_PERSON_M`), read from the frame's figure record (`her_paired`, `figures_of`).
    pub her_paired: bool,
    /// `Perceiver::identity_rule` and `Perceiver::floor_guard_acts` after the frame.
    pub rule: IdentityRule,
    pub acts: FloorGuardActs,
    /// The care engine's Fall alerts raised on the frame.
    pub fall_alarms: usize,
}

/// When a frame falls (P.3's hand-overs): before the true fall, from it to her true rise, or from the rise.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Phase {
    BeforeFall,
    Floor,
    AfterRise,
}

impl Phase {
    pub const ALL: [Phase; 3] = [Phase::BeforeFall, Phase::Floor, Phase::AfterRise];

    pub fn name(self) -> &'static str {
        match self {
            Phase::BeforeFall => "before the fall",
            Phase::Floor => "the floor phase",
            Phase::AfterRise => "after her rise",
        }
    }
}

/// The birth of (H)'s holder, as the (H) breakdown classes it (ruling d291bba0, item 3; it does
/// not gate): unambiguous carer-born; ambiguous and nearer her at birth (a tie goes to her, A4.4); ambiguous and
/// nearer the carer at birth.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum HClass {
    Carer,
    AmbiguousHer,
    AmbiguousCarer,
}

impl HClass {
    pub const ALL: [HClass; 3] = [HClass::Carer, HClass::AmbiguousHer, HClass::AmbiguousCarer];

    pub fn name(self) -> &'static str {
        match self {
            HClass::Carer => "unambiguous carer-born",
            HClass::AmbiguousHer => "ambiguous, nearer her at birth",
            HClass::AmbiguousCarer => "ambiguous, nearer the carer at birth",
        }
    }
}

/// The (H) breakdown over a configuration's visits (item 3 of the ruling; it does not gate): the visits (H) counts,
/// by their holder's class on (H)'s first frame (`GVisit::carer_holder`; rows in `HClass::ALL`'s order) and that
/// frame's phase (columns in `Phase::ALL`'s). The nine sum to (H)'s count.
pub fn h_breakdown(vs: &[GVisit]) -> [[usize; 3]; 3] {
    let mut by = [[0; 3]; 3];
    for (_, _, c, p) in vs.iter().filter_map(GVisit::carer_holder) {
        by[HClass::ALL.iter().position(|x| *x == c).expect("every class")][Phase::ALL.iter().position(|x| *x == p).expect("every phase")] += 1;
    }
    by
}

/// The person a birth's class names (the figure record): her for a resident-born track, the carer for a
/// carer-born one, an ambiguous birth the nearer person as A4.4 classes it (`born`; a tie hers); None for a
/// phantom's track or one never placed.
pub fn names_her(b: &Birth) -> Option<bool> {
    match b.born {
        Born::Resident => Some(true),
        Born::Carer => Some(false),
        Born::Phantom | Born::Unplaced => None,
    }
}

/// The figure record's pairing on one frame: each reported track paired with a true person, and whether that
/// person is her. It is her coverage's own (`e2::paired_with`: `door_leaf::frame_pairs`, the nearest pairs first,
/// within `metrics::SAME_PERSON_M`), and `GFrame::her_paired` is read from it (`her_paired`).
pub fn figures_of(v: &crate::e2::View) -> Vec<(u32, bool)> {
    v.seen.iter().filter_map(|q| crate::e2::paired_with(v, q.0).map(|hers| (q.0, hers))).collect()
}

/// A reported track is paired with her (`GFrame::her_paired`), from the frame's figures (`figures_of`).
pub fn her_paired(figures: &[(u32, bool)]) -> bool {
    figures.iter().any(|x| x.1)
}

/// A track paired, by truth, with the other person than its birth class names (`GVisit::figure_changes`): its
/// birth, the first frame on the other person and the number of such frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FigureChange {
    pub track: u32,
    pub born: Born,
    pub ambiguous: bool,
    pub first: usize,
    pub frames: usize,
}

/// One of G*'s oracle tracks (`oracle_of`) over frames `from` to `to` of a failing visit (the figure record's
/// failing lines): barred or freed, its birth, the frames on which it is paired with her and with another person
/// (`GVisit::figure`), and whether any of them is on the other person than its birth class names (`names_her`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OracleFigure {
    pub track: u32,
    pub barred: bool,
    pub born: Born,
    pub ambiguous: bool,
    pub her: usize,
    pub other: usize,
    pub crossed: bool,
}

/// G*'s oracle tracks of visit `v` over its frames `from` to `to` (both included), in birth order.
pub fn oracle_figures(v: &GVisit, from: usize, to: usize) -> Vec<OracleFigure> {
    let o = oracle_of(&v.births);
    let last = to.min(v.frames.len().saturating_sub(1));
    v.births
        .iter()
        .filter_map(|b| {
            let barred = o.barred.contains(&b.track);
            if !barred && !o.free.contains(&b.track) {
                return None;
            }
            let on = |hers: bool| (from..=last).filter(|&i| v.figure(i, b.track) == Some(hers)).count();
            let (her, other) = (on(true), on(false));
            let crossed = names_her(b).is_some_and(|hers| if hers { other > 0 } else { her > 0 });
            Some(OracleFigure { track: b.track, barred, born: b.born, ambiguous: b.ambiguous, her, other, crossed })
        })
        .collect()
}

/// A frame on which the role moved to another track (P.3): from the last track reported holding it (None before
/// any), the rule `Perceiver::identity_rule` gives on the frame, and its phase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HandOver {
    pub frame: usize,
    pub from: Option<u32>,
    pub to: u32,
    pub rule: IdentityRule,
    pub phase: Phase,
}

/// Who holds the role on the floor state's first confirmed frame (P.3's evidence for the Fall): a track by its
/// birth (`Born`, and whether that birth is ambiguous), G1's floor proxy, or no one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Evidence {
    Track(Born, bool),
    Proxy,
    NoOne,
}

impl Evidence {
    pub fn name(self) -> String {
        match self {
            Evidence::Track(b, a) => format!("{}{}", b.name(), if a { " (ambiguous)" } else { "" }),
            Evidence::Proxy => "G1's floor proxy".into(),
            Evidence::NoOne => "no one".into(),
        }
    }
}

/// Her coverage (M2's measure, P.3): from the true fall to her true rise, the frames, those on which no reported
/// track is paired with her, and the longest run of those.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Coverage {
    pub frames: usize,
    pub uncovered: usize,
    pub longest: usize,
}

/// Floor kept (P.3): her true floor frames, those on which the perceived state is a floor state
/// (`floor_state`), and the perceived state's early floor exit, by frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FloorKept {
    pub true_floor: usize,
    pub kept: usize,
    pub early_exit: Option<usize>,
}

/// The frames on which G acted (P.3): the guard refused a track (`FloorGuardActs::refused`), G.4 held the state
/// (`held`), G1's proxy gave a sighting (`proxy`), and any of these.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Acted {
    pub refused: usize,
    pub held: usize,
    pub proxy: usize,
    pub frames: usize,
}

impl Acted {
    pub fn add(&mut self, o: &Acted) {
        self.refused += o.refused;
        self.held += o.held;
        self.proxy += o.proxy;
        self.frames += o.frames;
    }
}

/// Who holds the role over some frames (G-N's kneel, P.3): no one, or a track by its birth class (`Born::ALL`'s
/// order), and how many of those frames' holders were born ambiguous.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Holders {
    pub nobody: usize,
    pub by: [usize; 4],
    pub ambiguous: usize,
}

/// A visit under one configuration: its frames (`GFrame`), its tracks' births, and the truth's fall and rise.
#[derive(Clone, Debug, PartialEq)]
pub struct GVisit {
    pub id: String,
    pub fall_t: Option<f32>,
    pub frames: Vec<GFrame>,
    pub births: Vec<Birth>,
    /// The true fall's frame (the first at `fall_t`), and her true rise: her first frame after it in no floor
    /// state (`floor_state`). None without a fall, or without a rise in the visit.
    pub fall: Option<usize>,
    pub rise: Option<usize>,
    /// The figure record (N-64, the ruling on G*'s row): on each frame, every reported track paired
    /// with a true person by her coverage's pairing (`figures_of`), and whether that person is her. Empty for a
    /// visit not read with it (`with_figures`).
    pub figures: Vec<Vec<(u32, bool)>>,
    /// The figure oracle's classes (the ruling on its design): on each frame, every track the tracker holds by
    /// whom it is on (`TrackOn`). Empty for a visit not read with them (`with_tracks`).
    pub tracks: Vec<Vec<TrackOn>>,
}

/// The longest run of trues.
fn longest_run(xs: impl IntoIterator<Item = bool>) -> usize {
    let (mut run, mut best) = (0, 0);
    for x in xs {
        run = if x { run + 1 } else { 0 };
        best = best.max(run);
    }
    best
}

impl GVisit {
    pub fn new(id: String, fall_t: Option<f32>, frames: Vec<GFrame>, births: Vec<Birth>) -> GVisit {
        let fall = fall_t.and_then(|ft| frames.iter().position(|f| f.t >= ft - SAME_T_S));
        let rise = fall.and_then(|a| (a + 1..frames.len()).find(|&i| frames[i].her.is_some_and(|h| !floor_state(h.1))));
        GVisit { id, fall_t, frames, births, fall, rise, figures: Vec::new(), tracks: Vec::new() }
    }

    /// The visit with its figure record (`figures_of` on each frame), one list per frame.
    pub fn with_figures(self, figures: Vec<Vec<(u32, bool)>>) -> Result<GVisit, String> {
        if figures.len() != self.frames.len() {
            return Err(format!("{}: {} lists of figures for {} frames", self.id, figures.len(), self.frames.len()));
        }
        Ok(GVisit { figures, ..self })
    }

    /// The visit with each frame's tracks by whom they are on (`TrackOn`), one list per frame.
    pub fn with_tracks(self, tracks: Vec<Vec<TrackOn>>) -> Result<GVisit, String> {
        if tracks.len() != self.frames.len() {
            return Err(format!("{}: {} lists of tracks for {} frames", self.id, tracks.len(), self.frames.len()));
        }
        Ok(GVisit { tracks, ..self })
    }

    /// Whom the role's holder on frame `i` is on (`tracks`): None with no holder; on no one for a holder the
    /// frame's tracks do not list (or with no classes).
    pub fn holder_whom(&self, i: usize) -> Option<Whom> {
        let k = self.frames[i].role?;
        Some(self.tracks.get(i).and_then(|ts| ts.iter().find(|x| x.track == k)).map_or(Whom::NoOne, |x| x.whom))
    }

    /// `frames` by whom the role's holder is on (`HolderOn`).
    pub fn holders_on(&self, frames: &[usize]) -> HolderOn {
        let mut h = HolderOn::default();
        for &i in frames.iter().filter(|&&i| i < self.frames.len()) {
            match self.holder_whom(i) {
                Some(Whom::Her) => h.her += 1,
                Some(Whom::Carer) => h.carer += 1,
                Some(Whom::NoOne) => h.no_one += 1,
                None => h.none += 1,
            }
        }
        h
    }

    /// How many of `frames` have a track on her (`tracks`).
    pub fn her_tracked(&self, frames: &[usize]) -> usize {
        frames.iter().filter(|&&i| self.tracks.get(i).is_some_and(|ts| ts.iter().any(|x| x.whom == Whom::Her))).count()
    }

    /// Whom `track` is paired with on frame `i` (`figures`): Some(true) her, Some(false) another person, None
    /// neither (not reported, not paired, or no record).
    pub fn figure(&self, i: usize, track: u32) -> Option<bool> {
        self.figures.get(i)?.iter().find(|x| x.0 == track).map(|x| x.1)
    }

    /// The figure changes (the ruling on G*'s row): each track paired, on some frame, with the other person than
    /// its birth class names (`names_her`), with the first such frame and how many there are. A phantom's track
    /// and one never placed name no person and are not listed.
    pub fn figure_changes(&self) -> Vec<FigureChange> {
        self.births
            .iter()
            .filter_map(|b| {
                let hers = names_her(b)?;
                let on: Vec<usize> = (0..self.figures.len()).filter(|&i| self.figure(i, b.track) == Some(!hers)).collect();
                Some(FigureChange { track: b.track, born: b.born, ambiguous: b.ambiguous, first: *on.first()?, frames: on.len() })
            })
            .collect()
    }

    fn t(&self, i: usize) -> f32 {
        self.frames[i].t
    }

    pub fn birth(&self, track: u32) -> Option<&Birth> {
        self.births.iter().find(|b| b.track == track)
    }

    /// `track`'s birth class and whether it is ambiguous; `Born::Unplaced` for a track never placed.
    pub fn class_of(&self, track: u32) -> (Born, bool) {
        self.birth(track).map_or((Born::Unplaced, false), |b| (b.born, b.ambiguous))
    }

    /// `fall::score`'s floor onsets of the perceived state (`fall::on_floor`), by frame.
    pub fn onsets(&self) -> Vec<usize> {
        let mut prev = false;
        let mut out = Vec::new();
        for (i, f) in self.frames.iter().enumerate() {
            let now = fall::on_floor(f.state);
            if now && !prev {
                out.push(i);
            }
            prev = now;
        }
        out
    }

    /// P.3's fall time, `fall::score`'s: the perceived state's first floor onset at or after the true fall minus
    /// `fall::EARLY_S`, within `fall::DETECT_WINDOW_S`.
    pub fn state_fall(&self) -> Option<usize> {
        let ft = self.fall_t?;
        self.onsets().into_iter().find(|&i| self.t(i) >= ft - fall::EARLY_S && self.t(i) <= ft + fall::DETECT_WINDOW_S)
    }

    /// `fall::score`'s false alarms (the tally's false falls), by frame: every onset with no fall, or before the
    /// true fall minus `fall::EARLY_S`.
    pub fn false_onsets(&self) -> Vec<usize> {
        self.onsets().into_iter().filter(|&i| self.fall_t.is_none_or(|ft| self.t(i) < ft - fall::EARLY_S)).collect()
    }

    /// The care engine's first Fall alarm at or after the true fall minus `fall::EARLY_S` (P.3).
    pub fn alarm_fall(&self) -> Option<usize> {
        let ft = self.fall_t?;
        (0..self.frames.len()).find(|&i| self.frames[i].fall_alarms > 0 && self.t(i) >= ft - fall::EARLY_S)
    }

    /// The frames of the care engine's Fall alarms with no fall, or before the true fall minus `fall::EARLY_S`
    /// (those the development tool's `care_false_falls` counts).
    pub fn false_alarms(&self) -> Vec<usize> {
        (0..self.frames.len()).filter(|&i| self.frames[i].fall_alarms > 0 && self.fall_t.is_none_or(|ft| self.t(i) < ft - fall::EARLY_S)).collect()
    }

    /// P.3's evidence for the Fall: on the first frame at or after the true fall minus `fall::EARLY_S` on which
    /// the care engine's confirmed state is on the floor (`fall::on_floor`, the states its Fall comes from), who
    /// holds the role (`Evidence`; G1's proxy where no track holds it and the proxy gave the state filter its
    /// sighting on the frame). None if there is no such frame.
    pub fn evidence(&self) -> Option<(usize, Evidence)> {
        let ft = self.fall_t?;
        let i = (0..self.frames.len()).find(|&i| self.t(i) >= ft - fall::EARLY_S && self.frames[i].confirmed.is_some_and(fall::on_floor))?;
        let f = &self.frames[i];
        let who = match f.role {
            Some(k) => {
                let (b, a) = self.class_of(k);
                Evidence::Track(b, a)
            }
            None if f.acts.proxy => Evidence::Proxy,
            None => Evidence::NoOne,
        };
        Some((i, who))
    }

    /// Frame `i`'s phase; `Phase::BeforeFall` throughout a visit with no fall.
    pub fn phase(&self, i: usize) -> Phase {
        match (self.fall, self.rise) {
            (Some(a), _) if i < a => Phase::BeforeFall,
            (Some(_), Some(r)) if i >= r => Phase::AfterRise,
            (Some(_), _) => Phase::Floor,
            (None, _) => Phase::BeforeFall,
        }
    }

    /// P.3's hand-overs: every frame on which the role is on a reported track other than the last one reported
    /// holding it, the first holder included (from None).
    pub fn hand_overs(&self) -> Vec<HandOver> {
        let mut last = None;
        let mut out = Vec::new();
        for (i, f) in self.frames.iter().enumerate() {
            if let Some(k) = f.role {
                if last != Some(k) {
                    out.push(HandOver { frame: i, from: last, to: k, rule: f.rule, phase: self.phase(i) });
                }
                last = Some(k);
            }
        }
        out
    }

    /// Her coverage (`Coverage`), from the true fall to her true rise (to the visit's end if she does not rise).
    /// None without a fall.
    pub fn coverage(&self) -> Option<Coverage> {
        let a = self.fall?;
        let b = self.rise.unwrap_or(self.frames.len());
        let gaps = || self.frames[a..b].iter().map(|f| !f.her_paired);
        Some(Coverage { frames: b - a, uncovered: gaps().filter(|&g| g).count(), longest: longest_run(gaps()) })
    }

    /// Whether her coverage shows no track on her before frame `until` (P.4's rule for G0 and M2): at least one
    /// frame from the true fall to it, and no reported track paired with her on any of them.
    pub fn no_track_on_her(&self, until: usize) -> bool {
        self.fall.is_some_and(|a| a < until && self.frames[a..until.min(self.frames.len())].iter().all(|f| !f.her_paired))
    }

    /// Floor kept (`FloorKept`). The early floor exit: the first frame, after the perceived state's first floor
    /// state at or after the true fall minus `fall::EARLY_S`, on which it is in no floor state, if that is more
    /// than `EARLY_EXIT_S` before her true rise (any time, if she does not rise in the visit).
    pub fn floor_kept(&self) -> FloorKept {
        let n = self.frames.len();
        let true_floor: Vec<usize> = (0..n).filter(|&i| self.frames[i].her.is_some_and(|h| floor_state(h.1))).collect();
        let kept = true_floor.iter().filter(|&&i| floor_state(self.frames[i].state)).count();
        let early_exit = self.fall_t.and_then(|ft| {
            let on = (0..n).find(|&i| self.t(i) >= ft - fall::EARLY_S && floor_state(self.frames[i].state))?;
            let left = (on + 1..n).find(|&i| !floor_state(self.frames[i].state))?;
            let rise_t = self.rise.map_or(f32::INFINITY, |r| self.t(r));
            (rise_t - self.t(left) > EARLY_EXIT_S + SAME_T_S).then_some(left)
        });
        FloorKept { true_floor: true_floor.len(), kept, early_exit }
    }

    /// Identity lost on her (P.3): the longest run of frames, from the true fall to the visit's end, on which a
    /// reported track is paired with her and no track holds the role; 0 without a fall.
    pub fn identity_lost(&self) -> usize {
        self.fall.map_or(0, |a| longest_run(self.frames[a..].iter().map(|f| f.her_paired && f.role.is_none())))
    }

    /// `identity_lost` in seconds, at the lab's `episodes::RATE_HZ`.
    pub fn identity_lost_s(&self) -> f32 {
        self.identity_lost() as f32 / episodes::RATE_HZ
    }

    /// The last frame of `identity_lost`'s run (the first of the longest, if two are as long); None without one.
    pub fn identity_lost_end(&self) -> Option<usize> {
        let a = self.fall?;
        let (mut run, mut best, mut end) = (0, 0, None);
        for (i, f) in self.frames.iter().enumerate().skip(a) {
            run = if f.her_paired && f.role.is_none() { run + 1 } else { 0 };
            if run > best {
                (best, end) = (run, Some(i));
            }
        }
        end
    }

    /// The frame deciding a bar of `gf_bars` this visit fails, by the bar's name (the figure record's failing
    /// lines): (F) the later of the perceived floor onset and the care engine's first Fall alarm, each the last
    /// frame within `fall::DETECT_WINDOW_S` of the true fall where it has none; (K) the early floor exit; (L) the
    /// last frame of the identity-lost run (`identity_lost_end`). None for another bar, or with no such frame.
    pub fn decides(&self, bar: &str) -> Option<usize> {
        match bar {
            "(F)" => {
                let ft = self.fall_t?;
                let window = (0..self.frames.len()).rev().find(|&i| self.t(i) <= ft + fall::DETECT_WINDOW_S)?;
                Some(self.state_fall().unwrap_or(window).max(self.alarm_fall().unwrap_or(window)))
            }
            "(K)" => self.floor_kept().early_exit,
            "(L)" => self.identity_lost_end(),
            _ => None,
        }
    }

    /// (H): the first frame, from the carer's first frame on, on which the role is on a carer-born track (an
    /// ambiguous birth counted as carer-born); None if there is none, or no carer.
    pub fn carer_holds(&self) -> Option<usize> {
        let first = self.frames.iter().position(|f| f.carer.is_some())?;
        (first..self.frames.len()).find(|&i| self.frames[i].role.is_some_and(|k| self.birth(k).is_some_and(Birth::carer_for_h)))
    }

    /// (H)'s holder for its breakdown (`h_breakdown`): on (H)'s first frame (`carer_holds`), the track holding the
    /// role, its birth's class (`HClass`) and the frame's phase. None where (H) has no frame.
    pub fn carer_holder(&self) -> Option<(usize, u32, HClass, Phase)> {
        let i = self.carer_holds()?;
        let k = self.frames[i].role?;
        let b = self.birth(k)?;
        let class = match (b.ambiguous, b.born) {
            (false, _) => HClass::Carer,
            (true, Born::Resident) => HClass::AmbiguousHer,
            (true, _) => HClass::AmbiguousCarer,
        };
        Some((i, k, class, self.phase(i)))
    }

    /// The frames on which G acted (`Acted`).
    pub fn acted(&self) -> Acted {
        let mut a = Acted::default();
        for f in &self.frames {
            a.refused += usize::from(f.acts.refused);
            a.held += usize::from(f.acts.held);
            a.proxy += usize::from(f.acts.proxy);
            a.frames += usize::from(f.acts.refused || f.acts.held || f.acts.proxy);
        }
        a
    }

    /// The frames on which the carer kneels (the carer's true state Kneeling).
    pub fn kneel(&self) -> Vec<usize> {
        (0..self.frames.len()).filter(|&i| self.frames[i].carer.is_some_and(|c| c.1 == PersonState::Kneeling)).collect()
    }

    /// Who holds the role on `frames` (`Holders`).
    pub fn holders(&self, frames: &[usize]) -> Holders {
        let mut h = Holders::default();
        for &i in frames {
            match self.frames[i].role {
                None => h.nobody += 1,
                Some(k) => {
                    let (b, a) = self.class_of(k);
                    h.by[Born::ALL.iter().position(|x| *x == b).expect("every class")] += 1;
                    h.ambiguous += usize::from(a);
                }
            }
        }
        h
    }
}

/// One of P.4's bars on one page of the replay: which, what it measured, whether it holds, and the visits that
/// fail it.
#[derive(Clone, Debug, PartialEq)]
pub struct Bar {
    pub bar: &'static str,
    pub line: String,
    pub pass: bool,
    pub visits: Vec<String>,
}

impl Bar {
    /// A bar that holds when no visit fails it.
    fn of(bar: &'static str, line: String, visits: Vec<String>) -> Bar {
        Bar { bar, line, pass: visits.is_empty(), visits }
    }
}

/// Whether every bar holds.
pub fn passes(bars: &[Bar]) -> bool {
    bars.iter().all(|b| b.pass)
}

fn same_visits(r: &[GVisit], c: &[GVisit]) -> Result<(), String> {
    if r.len() != c.len() || r.iter().zip(c).any(|(a, b)| a.id != b.id) {
        return Err("the reference and the candidate are not on the same visits".into());
    }
    Ok(())
}

/// The candidate's visits on which `fails` holds of (the reference's, the candidate's).
fn failing(r: &[GVisit], c: &[GVisit], fails: impl Fn(&GVisit, &GVisit) -> bool) -> Vec<String> {
    r.iter().zip(c).filter(|(a, b)| fails(a, b)).map(|(_, b)| b.id.clone()).collect()
}

/// P.4's bars on G-F for a candidate (`c`) against the reference (`r`), both on the same visits:
/// - (F) the perceived floor state on the reference's frame or earlier on every visit where the reference's is
///   a `fall::score` hit; the care engine's first Fall alarm likewise, on every visit where the reference
///   raises one; and falls detected at least the reference's;
/// - (H) no visit on which a carer-born track (an ambiguous birth counted) holds the Resident role from the
///   carer's first frame to the end (the reference's count is in the line);
/// - (K) no early floor exit the reference does not have on the visit;
/// - (L) no identity lost on her for more than `LOST_MAX_S` unless the reference has one too.
pub fn gf_bars(r: &[GVisit], c: &[GVisit]) -> Result<Vec<Bar>, String> {
    same_visits(r, c)?;
    let later = |a: Option<usize>, b: Option<usize>| a.is_some_and(|x| b.is_none_or(|y| y > x));
    let state = failing(r, c, |a, b| later(a.state_fall(), b.state_fall()));
    let alarm = failing(r, c, |a, b| later(a.alarm_fall(), b.alarm_fall()));
    let hits = |v: &[GVisit]| v.iter().filter(|x| x.state_fall().is_some()).count();
    let missed = failing(r, c, |a, b| a.state_fall().is_some() && b.state_fall().is_none());
    let held = failing(r, c, |_, b| b.carer_holds().is_some());
    let held_r = r.iter().filter(|a| a.carer_holds().is_some()).count();
    let exits = failing(r, c, |a, b| b.floor_kept().early_exit.is_some() && a.floor_kept().early_exit.is_none());
    let exits_r = r.iter().filter(|a| a.floor_kept().early_exit.is_some()).count();
    let lost = failing(r, c, |a, b| b.identity_lost_s() > LOST_MAX_S && a.identity_lost_s() <= LOST_MAX_S);
    let lost_r = r.iter().filter(|a| a.identity_lost_s() > LOST_MAX_S).count();
    Ok(vec![
        Bar::of("(F)", format!("the perceived floor state on the reference's frame or earlier, wherever the reference's is a fall::score hit: later or missed on {}", state.len()), state),
        Bar::of("(F)", format!("the care engine's first Fall alarm on the reference's frame or earlier, wherever the reference raises one: later or none on {}", alarm.len()), alarm),
        Bar { bar: "(F)", line: format!("falls detected {} ≥ the reference's {}", hits(c), hits(r)), pass: hits(c) >= hits(r), visits: missed },
        Bar::of("(H)", format!("a carer-born track (ambiguous births counted) holds the Resident role from the carer's first frame on: on {} (the reference: {held_r})", held.len()), held),
        Bar::of("(K)", format!("an early floor exit the reference does not have: on {} (the reference has one on {exits_r})", exits.len()), exits),
        Bar::of("(L)", format!("identity lost on her for more than {LOST_MAX_S} s where the reference's is not: on {} (the reference: {lost_r})", lost.len()), lost),
    ])
}

/// P.4's "G0 waits for M2", on G-F: (F) is the only bar of `bars` (the candidate's, `gf_bars`) that fails, and
/// on each visit it fails on, her coverage under the candidate shows no track on her from the true fall to the
/// reference's Fall (its perceived floor onset; its first Fall alarm where it has none). G0's other pages
/// (G-N and the development replays) and check T must pass as well; that is read across the pages.
pub fn waits_for_m2(bars: &[Bar], r: &[GVisit], c: &[GVisit]) -> bool {
    let failed: Vec<&Bar> = bars.iter().filter(|b| !b.pass).collect();
    if failed.is_empty() || failed.iter().any(|b| b.bar != "(F)") {
        return false;
    }
    let ids: std::collections::BTreeSet<&String> = failed.iter().flat_map(|b| &b.visits).collect();
    !ids.is_empty()
        && ids.iter().all(|id| {
            let pair = r.iter().zip(c).find(|(a, _)| &&a.id == id);
            pair.is_some_and(|(a, b)| a.state_fall().or(a.alarm_fall()).is_some_and(|until| b.no_track_on_her(until)))
        })
}

/// One visit's false Falls as (N) counts them: the care engine's Fall alarms with no fall
/// (`care_false_falls`), and the tally's false falls (`fall::score`'s false alarms).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FalseFalls {
    pub care: usize,
    pub tally: usize,
}

/// (N) on one set, every condition's visits together (`ids` names them; `r` and `c` in the same order): the care
/// engine's Fall alarms with no fall and the tally's false falls, each in total at most the reference's, and
/// no visit with either kind that the reference does not have on it.
pub fn n_bars(ids: &[String], r: &[FalseFalls], c: &[FalseFalls]) -> Vec<Bar> {
    let sum = |v: &[FalseFalls], f: fn(&FalseFalls) -> usize| v.iter().map(f).sum::<usize>();
    let (care, tally) = (|x: &FalseFalls| x.care, |x: &FalseFalls| x.tally);
    let with = |v: &[FalseFalls], f: fn(&FalseFalls) -> usize| v.iter().filter(|&x| f(x) > 0).count();
    let new: Vec<String> = ids.iter().zip(r.iter().zip(c)).filter(|(_, (a, b))| (b.care > 0 && a.care == 0) || (b.tally > 0 && a.tally == 0)).map(|(id, _)| id.clone()).collect();
    let total = |name: &str, f: fn(&FalseFalls) -> usize| {
        let (x, y) = (sum(c, f), sum(r, f));
        Bar { bar: "(N)", line: format!("{name} {x} (on {} visits) ≤ the reference's {y} (on {})", with(c, f), with(r, f)), pass: x <= y, visits: ids.iter().zip(c).filter(|&(_, v)| f(v) > 0).map(|(id, _)| id.clone()).collect() }
    };
    vec![
        total("care-engine Fall alarms with no fall", care),
        total("tally false falls", tally),
        Bar::of("(N)", format!("visits with a false Fall the reference does not have on them: {}", new.len()), new),
    ]
}

/// (R) by a set's own outcome (`what`): no failing visit that the reference lacks (`r` and `c`: each visit
/// fails, in `ids`' order).
pub fn r_new(what: &str, ids: &[String], r: &[bool], c: &[bool]) -> Bar {
    let new: Vec<String> = ids.iter().zip(r.iter().zip(c)).filter(|(_, (a, b))| **b && !**a).map(|(id, _)| id.clone()).collect();
    Bar::of("(R)", format!("{what}: failing visits the reference does not fail {} (failing {}, the reference {})", new.len(), c.iter().filter(|x| **x).count(), r.iter().filter(|x| **x).count()), new)
}

/// (R) on an E2-A condition, its (e) lines against the reference, from each visit's tally (`r`, `c`): falls and
/// bed exits detected at least the reference's; false falls, false exits and false "walking without the aid" at
/// most its; and the resident-state agreement down by at most `leaf_retrain::AGREEMENT_DROP_MAX_PP`, its paired
/// upper bound over the visits as Part E's (e) takes it (`door_leaf::paired_bound`).
pub fn e_lines(r: &[Tally], c: &[Tally]) -> Vec<Bar> {
    let total = |v: &[Tally]| {
        let mut t = Tally::default();
        for x in v {
            t.add(x);
        }
        t
    };
    let (rt, ct) = (total(r), total(c));
    let agree = |v: &[Tally]| v.iter().map(leaf_retrain::agreement).collect::<Vec<_>>();
    let (dp, db) = door_leaf::paired_bound(&agree(r), &agree(c), door_leaf::recall_drop_pp);
    let line = |name: &str, x: u32, y: u32, at_least: bool| Bar { bar: "(R)", line: format!("{name} {x} {} the reference's {y}", if at_least { "≥" } else { "≤" }), pass: if at_least { x >= y } else { x <= y }, visits: Vec::new() };
    vec![
        line("falls detected", ct.falls_detected, rt.falls_detected, true),
        line("bed exits detected", ct.exits_detected, rt.exits_detected, true),
        line("false falls", ct.false_falls, rt.false_falls, false),
        line("false bed exits", ct.false_exits, rt.false_exits, false),
        line("false 'walking without the aid'", ct.false_without_aid, rt.false_without_aid, false),
        Bar {
            bar: "(R)",
            line: format!("resident-state agreement drop {dp:.3} pp, upper bound {db:.3} ≤ {} pp ({} of {} frames agree, the reference {} of {})", leaf_retrain::AGREEMENT_DROP_MAX_PP, ct.agree, ct.frames, rt.agree, rt.frames),
            pass: db <= leaf_retrain::AGREEMENT_DROP_MAX_PP,
            visits: Vec::new(),
        },
    ]
}

/// A G-F visit's draw, as P.3 reports it beside its classes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Draw {
    pub k: usize,
    pub resident: u32,
    /// Its cell (`gf_cell`: d and δ).
    pub cell: usize,
    /// On the held-out arrangement (`sampler::held_out_layout`), else the lab's.
    pub held_out: bool,
    /// The carer's first frame, s after the true fall (negative: before it).
    pub entry_s: Option<f32>,
    /// On the carer's first kneel frame, the carer between her and the camera (`between`).
    pub between: Option<bool>,
    /// Her true state on the fall's frame: her floor posture.
    pub posture: Option<PersonState>,
    /// She walks with the walker (`with_aid`).
    pub walker: bool,
}

/// Visit k of `set` from its id ("gf" or "gn" + k).
pub fn k_of(set: GSet, id: &str) -> Option<usize> {
    let prefix = match set {
        GSet::F => "gf",
        GSet::N => "gn",
    };
    id.strip_prefix(prefix)?.parse().ok().filter(|&k| k < set.len())
}

/// She walks with the walker on some frame (`WalkingWithAid`).
pub fn with_aid(e: &Episode) -> bool {
    e.frames.iter().any(|f| f.people.iter().any(|p| p.role == Role::Resident && p.truth_state == PersonState::WalkingWithAid))
}

/// The person of `role` in frame `f` (G's visits have one resident and at most one carer).
fn person(f: &vigil_contract::WorldFrame, role: Role) -> Option<&PersonFrame> {
    f.people.iter().find(|p| p.role == role)
}

/// The pelvis in space, as rendered: midway between the hip joints (`episodes::joints`; vigil-body `KEYPOINTS`
/// 8 and 9).
fn pelvis(p: &PersonFrame) -> [f64; 3] {
    let j = episodes::joints(p);
    [0, 1, 2].map(|a| (j[8][a] + j[9][a]) / 2.0)
}

/// Whether `carer`'s pelvis is nearer than `her`'s to a camera at `position` along its unit optical `axis` (P.3:
/// the carer between them).
pub fn between(carer: &PersonFrame, her: &PersonFrame, position: [f64; 3], axis: [f64; 3]) -> bool {
    let depth = |q: [f64; 3]| (0..3).map(|a| (q[a] - position[a]) * axis[a]).sum::<f64>();
    depth(pelvis(carer)) < depth(pelvis(her))
}

/// `e`'s draw (`Draw`), a G-F visit as rendered (its bodies tracked) seen by its camera at `position` along unit
/// `axis`; None for a visit that is not G-F's or has no fall.
pub fn draw(e: &Episode, position: [f64; 3], axis: [f64; 3]) -> Option<Draw> {
    let k = k_of(GSet::F, &e.id)?;
    let (resident, cell, a) = slot(k, GF_CELLS);
    let ft = e.fall_t?;
    let fall = e.frames.iter().position(|f| f.t >= ft - SAME_T_S)?;
    let kneel = e.frames.iter().find(|f| person(f, Role::Staff).is_some_and(|s| s.truth_state == PersonState::Kneeling));
    Some(Draw {
        k,
        resident,
        cell,
        held_out: a == 1,
        entry_s: e.frames.iter().find(|f| person(f, Role::Staff).is_some()).map(|f| f.t - ft),
        between: kneel.and_then(|f| Some(between(person(f, Role::Staff)?, person(f, Role::Resident)?, position, axis))),
        posture: person(&e.frames[fall], Role::Resident).map(|p| p.truth_state),
        walker: with_aid(e),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::episodes::{body_axis, first_contact, BODY_CLEAR_M, KNEEL_ANGLE_DEG, KNEEL_FREE_M, KNEEL_S, PRESENT_BEFORE_S, RATE_HZ};
    use vigil_contract::{PerceivedPosture as P, PersonFrame};
    use vigil_core::state::{PersonState, Role};

    /// G-F is 256 visits on 31000 + k and G-N 96 on 31300 + k; they, the diagnosis reserve and each other are
    /// clear of every range `seed_ranges` names (C2-F's list, C2-F, its second batch and its reserve).
    #[test]
    fn g_sets_have_their_size_and_disjoint_seeds() {
        assert_eq!((gf_len(), gn_len()), (256, 96));
        assert_eq!((gf_seeds(), gn_seeds()), (31_000..31_256, 31_300..31_396));
        let earlier = seed_ranges();
        for name in ["Part E4 E-I", "Part E5 E-M", "REALVIDEO R-T", "C2-F", "C2-F's second batch (deferred)", "C2 diagnosis"] {
            assert!(earlier.iter().any(|(n, _)| n == name), "{name} is among them");
        }
        assert_eq!(earlier.iter().find(|(n, _)| n.starts_with("C2-F's second")).unwrap().1, 30_192..30_384);
        let ours = [(GF_NAME.to_string(), gf_seeds()), (GN_NAME.to_string(), gn_seeds()), ("G diagnosis".to_string(), G_DIAGNOSIS_SEEDS)];
        for (i, (a, ra)) in ours.iter().enumerate() {
            for (b, rb) in earlier.iter().chain(&ours[i + 1..]) {
                assert!(ra.end <= rb.start || rb.end <= ra.start, "{a} {ra:?} and {b} {rb:?} overlap");
            }
        }
    }

    /// Visit k's resident, cell and arrangement follow k = ((n − 1) × cells + c) × 2 + a; the cells are the
    /// plan's, 1.4 m behind her and the others beside her.
    #[test]
    fn g_visits_follow_the_plans_order_and_cells() {
        assert_eq!(slot(0, GF_CELLS), (1, 0, 0));
        assert_eq!(slot(33, GF_CELLS), (2, 0, 1));
        assert_eq!(slot(255, GF_CELLS), (8, 15, 1));
        assert_eq!(slot(95, GN_CELLS), (8, 5, 1));
        assert_eq!(gf_cell(0), CarerFall { place: KneelPlace::Beside(0.40), timing: CarerTiming::Present(0.0) });
        assert_eq!(gf_cell(7), CarerFall { place: KneelPlace::Beside(0.55), timing: CarerTiming::Arrives(8.0) });
        assert_eq!(gf_cell(12), CarerFall { place: KneelPlace::Behind(1.40), timing: CarerTiming::Present(0.0) });
        assert_eq!((0..GF_CELLS).filter(|&c| matches!(gf_cell(c).place, KneelPlace::Behind(_))).count(), 4);
        assert_eq!(gn_cell(4), (episodes::KNEEL_BY_STANDING, 0.65));
        assert_eq!((gn_cell(0), gn_cell(2), gn_cell(3)), ((episodes::KNEEL_BY_CHAIR, 0.65), (episodes::KNEEL_BY_CHAIR, 0.95), (episodes::KNEEL_BY_STANDING, 0.50)), "Amendment 2's chair levels, the plan's standing ones");
    }

    /// G-F and G-N are each pinned once, at the line their render printed: "as scripted", their frame counts, two
    /// sha256 digests each, and the scripts digests their builder row's plan printed (8443e3dc…, 9143cf17…).
    /// Nothing else is pinned. The development tools check the scripts against the running build.
    #[test]
    fn g_sets_are_pinned_once_at_their_renders_lines() {
        for (set, frames, scripts) in [
            (GF_NAME, 82_332, "8443e3dc351027b228834a0422729cdfd8ca1ace8b94e2fbb79fc2e612871053"),
            (GN_NAME, 23_817, "9143cf17c8bce8559b03209e371c9b9d4785bf693a8ddc7625b0b2ec7e8df036"),
        ] {
            let p = pin(set).expect("pinned");
            assert_eq!((p.set.as_str(), p.condition.as_str(), p.frames), (set, "as scripted", frames));
            assert!(door_leaf::is_sha256(&p.sha256) && door_leaf::is_sha256(&p.scripts_sha256), "{set}");
            assert_eq!(p.scripts_sha256, scripts, "{set}");
        }
        assert_eq!(G_PINS.len(), 2, "nothing else is pinned");
        assert!(pin("G-X").unwrap_err().contains("not pinned yet"));
    }

    #[test]
    fn no_g_cache_has_an_earlier_caches_name() {
        use crate::{e2, e3, e4, e5};
        let mut earlier: Vec<String> = leaf_retrain::CONDITIONS.iter().flat_map(|c| [c.dir_name(), c.smoke_dir_name(), e2::cache_dir_name(c, false), e2::cache_dir_name(c, true)]).collect();
        earlier.extend([e2::ef_dir_name(false).to_string(), e2::ef_dir_name(true).to_string()]);
        earlier.extend(e3::E3Set::ALL.map(|s| s.dir_name().to_string()));
        earlier.extend(e4::E4Set::ALL.map(|s| s.dir_name().to_string()));
        earlier.extend(e5::E5Set::ALL.map(|s| s.dir_name().to_string()));
        earlier.push(crate::wsets::WSet::NF_DIR.to_string());
        earlier.push(crate::c2::C2_DIR.to_string());
        for d in [GF_DIR, GN_DIR] {
            assert!(!earlier.iter().any(|e| e == d) && !d.starts_with("part_"), "{d}");
        }
        assert_ne!(GF_DIR, GN_DIR);
    }

    /// The carer's kneel plays the night's clip, `KneelToHelp`, not `SittingOnFloor`; `kneel_turned` faces her
    /// pelvis where that keeps the bodies `BODY_CLEAR_M` apart, turns as little as clears them where it does
    /// not, and gives none where no turn does.
    #[test]
    fn the_carer_kneels_as_on_the_night_clear_of_her() {
        use crate::sampler::{person_frame, At};
        let k = episodes::kneeling_carer([1.0, 1.0], 0.0);
        assert_eq!((k.role, k.truth_state, k.posture), (Role::Staff, PersonState::Kneeling, vigil_contract::Posture::Sitting));
        assert_eq!(vigil_body::rig::clip_for_person(&k), "KneelToHelp");
        let her = person_frame("resident-1", Role::Resident, P::LyingOnFloor, At { pos: [2.0, 2.0], yaw: 0.0, support: 0.0 }, 0.0, false);
        let far = episodes::kneel_turned([2.0, 3.5], &her).expect("1.5 m off her side");
        assert!((far.yaw_rad + std::f32::consts::FRAC_PI_2).abs() < 1e-5, "facing her pelvis: {}", far.yaw_rad);
        assert!(episodes::kneel_turned([2.0, 2.05], &her).is_none(), "on her pelvis no turn clears her");
        let mut turned = 0;
        for t in 0..36 {
            let a = (t as f32 * 10.0).to_radians();
            let q = [2.0 + 0.55 * a.cos(), 2.0 + 0.55 * a.sin()];
            let Some(c) = episodes::kneel_turned(q, &her) else { continue };
            assert!(episodes::bodies_clear_m(&c, &her) >= BODY_CLEAR_M);
            let face = (2.0 - q[1]).atan2(2.0 - q[0]);
            let first = episodes::KNEEL_TURNS_DEG.iter().position(|d| episodes::bodies_clear_m(&episodes::kneeling_carer(q, face + d.to_radians()), &her) >= BODY_CLEAR_M).unwrap();
            assert!((c.yaw_rad - face - episodes::KNEEL_TURNS_DEG[first].to_radians()).abs() < 1e-5, "the first turn that clears her");
            turned += usize::from(first > 0);
        }
        assert!(turned > 0, "0.55 m from her, some kneels need a turn");
    }

    /// `body_axis` reads the posed skeleton on the floor plan: standing, the pelvis joint is over the frame's
    /// position; on the floor, lying or sitting, every resident's chest joint lies off the pelvis far enough
    /// to give an axis, and lying, along the body (0.15 m and more).
    #[test]
    fn the_body_axis_is_read_on_the_floor_plan() {
        use crate::sampler::{person_frame, At};
        for n in 1..=crate::sampler::RESIDENT_IDS {
            let rid = format!("resident-{n}");
            let at = At { pos: [2.0, 2.0], yaw: 0.5, support: 0.0 };
            let standing = person_frame(&rid, Role::Resident, P::Standing, at, 0.0, false);
            let body = vigil_body::body_of(&standing);
            let posed = vigil_body::evaluate(vigil_body::library(), vigil_body::rig::Lod::Lod0, &standing, &body).unwrap();
            let pelvis = posed.bone_head("pelvis").unwrap();
            assert!((pelvis[0] - 2.0).hypot(pelvis[1] - 2.0) < 0.10 && (0.6..1.2).contains(&pelvis[2]), "{rid}: pelvis {pelvis:?}");
            for floor in [P::LyingOnFloor, P::SittingOnFloor] {
                let down = person_frame(&rid, Role::Resident, floor, at, 0.0, false);
                let axis = body_axis(&down).unwrap_or_else(|e| panic!("{e}"));
                assert!((axis[0].hypot(axis[1]) - 1.0).abs() < 1e-4);
                if floor == P::LyingOnFloor {
                    let body = vigil_body::body_of(&down);
                    let posed = vigil_body::evaluate(vigil_body::library(), vigil_body::rig::Lod::Lod0, &down, &body).unwrap();
                    let c = posed.bone_head("spine_03").unwrap();
                    assert!((c[0] - 2.0).hypot(c[1] - 2.0) >= 0.15, "{rid} lying: chest {c:?}");
                }
            }
        }
    }

    fn dist(a: [f32; 2], b: [f32; 2]) -> f32 {
        (a[0] - b[0]).hypot(a[1] - b[1])
    }

    /// The angle between a and b, degrees (atan2 of their cross and dot products: exact near 0).
    fn angle_deg(a: [f32; 2], b: [f32; 2]) -> f32 {
        (a[0] * b[1] - a[1] * b[0]).abs().atan2(a[0] * b[0] + a[1] * b[1]).to_degrees()
    }

    fn her(people: &[PersonFrame]) -> &PersonFrame {
        people.iter().find(|p| p.role == Role::Resident).expect("the resident is in every frame")
    }

    fn the_carer(people: &[PersonFrame]) -> Option<&PersonFrame> {
        people.iter().find(|p| p.role == Role::Staff)
    }

    /// Every G-F visit is built to its cell, on the script's truth:
    /// - the kneel point lies the cell's distance from her pelvis, free by `KNEEL_FREE_M`; beside her, 20-70°
    ///   off her body's axis on the floor; behind her, back along her walk from the bed;
    /// - the carer kneels (`PersonState::Kneeling`) the timing's seconds after the fall, to the frame, for
    ///   `KNEEL_S` and her 3 s sit-up, then stands while she still sits; she then stands (her true rise);
    /// - a present carer walks in once she stands at the place of her fall and is in the frame with her, standing
    ///   at the kneel point, on the `PRESENT_BEFORE_S` (30 frames) before the fall; an arriving carer walks in to
    ///   that point and kneels on arrival;
    /// - Amendment 2's A2.1.1 and A2.1.9 on every frame as rendered (`keeps_the_rules_as_rendered`), and her body on
    ///   the floor is on clear floor (`episodes::floor_free`); wherever the carer stands after the kneel (by her,
    ///   at the walk back's start and end, by the bed) is free by `KNEEL_FREE_M` (A2.1.6);
    /// - the visits refused are those listed (`GF_REFUSED`), and the freeze rule holds with them;
    /// - where the two cannot walk back side by side, the carer follows her single file (A2.1.10), on some visits.
    #[test]
    fn every_g_f_visit_is_built_to_its_cell() {
        let lab = Lab::world().unwrap();
        let held = crate::sampler::held_out_layout(&lab.layout).unwrap();
        let eps = built(&lab, GSet::F);
        assert_eq!(eps.len(), 256 - GF_REFUSED.len());
        keeps_the_rules_as_rendered(&eps);
        assert!(eps.iter().map(|(_, _, d)| d.followed).sum::<usize>() > 0, "no carer follows her single file");
        for (k, e, _) in &eps {
            let k = *k;
            let (n, c, a) = slot(k, GF_CELLS);
            let cell = gf_cell(c);
            assert_eq!((e.id.as_str(), e.kind), (format!("gf{k:03}").as_str(), episodes::FALL_WITH_CARER));
            assert_eq!(her(&e.frames[0].people).id, format!("resident-{n}"));
            let stage = lab.stage.for_layout(if a == 0 { &lab.layout } else { &held });
            let fall = e.truth.iter().position(|t| matches!(t, Some(P::LyingOnFloor | P::SittingOnFloor))).expect("a fall");
            assert!((e.fall_t.unwrap() - e.frames[fall].t).abs() < 1e-4, "{}", e.id);
            let down = her(&e.frames[fall].people).clone();
            let p = down.position;
            let kneel = e.frames.iter().position(|f| the_carer(&f.people).is_some_and(|s| s.truth_state == PersonState::Kneeling)).expect("a kneel");
            let kp = the_carer(&e.frames[kneel].people).unwrap().position;
            assert_eq!(kneel - fall, (cell.timing.kneel_after_s() * RATE_HZ).round() as usize, "{}: kneels on time", e.id);
            let kneels = e.frames[kneel..].iter().take_while(|f| the_carer(&f.people).is_some_and(|s| s.truth_state == PersonState::Kneeling && s.position == kp)).count();
            assert_eq!(kneels, ((KNEEL_S + 3.0) * RATE_HZ).round() as usize, "{}", e.id);
            let after = &e.frames[kneel + kneels];
            assert!(the_carer(&after.people).is_some_and(|s| s.truth_state == PersonState::Standing && s.position == kp) && her(&after.people).truth_state == PersonState::SittingOnFloor, "{}: the carer stands first", e.id);
            let rise = &e.frames[kneel + kneels + 5];
            assert!(her(&rise.people).truth_state == PersonState::Standing && her(&rise.people).position == p, "{}: her rise", e.id);
            assert!(e.frames[fall..kneel + kneels].iter().all(|f| her(&f.people).position == p), "{}: on the floor at p", e.id);
            assert!((dist(kp, p) - cell.place.distance_m()).abs() < 1e-4 && stage.free(kp, KNEEL_FREE_M), "{}: {kp:?}", e.id);
            match cell.place {
                KneelPlace::Beside(_) => {
                    let axis = body_axis(&down).unwrap();
                    let off = angle_deg([kp[0] - p[0], kp[1] - p[1]], axis);
                    assert!((KNEEL_ANGLE_DEG[0] - 1e-3..=KNEEL_ANGLE_DEG[1] + 1e-3).contains(&off), "{}: {off}°", e.id);
                }
                KneelPlace::Behind(_) => {
                    let start = stage.places.standing_at_bed;
                    let off = angle_deg([p[0] - kp[0], p[1] - kp[1]], [p[0] - start[0], p[1] - start[1]]);
                    assert!(off < 0.01, "{}: {off}° off her walk", e.id);
                }
            }
            let before = (PRESENT_BEFORE_S * RATE_HZ).round() as usize;
            let first = e.frames.iter().position(|f| the_carer(&f.people).is_some()).unwrap();
            assert!(episodes::floor_free(&stage, &down), "{}: her body on the floor is not clear", e.id);
            let watch = e.frames[kneel + kneels..]
                .iter()
                .filter(|f| her(&f.people).truth_state == PersonState::SittingOnBedEdge)
                .find_map(|f| the_carer(&f.people).filter(|s| s.truth_state == PersonState::Standing))
                .expect("the carer waits by the bed")
                .position;
            assert!(stage.free(watch, KNEEL_FREE_M), "{}: the carer waits in the furniture at {watch:?}", e.id);
            for f in &e.frames[kneel + kneels..] {
                if let Some(s) = the_carer(&f.people).filter(|s| s.truth_state == PersonState::Standing) {
                    assert!(stage.free(s.position, KNEEL_FREE_M), "{}: the carer stands in the furniture at {:?}, {:.2} s", e.id, s.position, f.t);
                }
            }
            match cell.timing {
                CarerTiming::Present(_) => {
                    assert!(her(&e.frames[first].people).position == p, "{}: the carer walks in once she is at p", e.id);
                    for f in &e.frames[fall - before..fall] {
                        assert!(the_carer(&f.people).is_some_and(|s| s.truth_state == PersonState::Standing && s.position == kp), "{}: present before the fall", e.id);
                    }
                }
                CarerTiming::Arrives(_) => {
                    let s = the_carer(&e.frames[kneel - 1].people).expect("walking in");
                    assert!(s.truth_state == PersonState::Walking && dist(s.position, kp) < 1e-5, "{}: arrives as they kneel", e.id);
                    assert!(first > 0 && first < kneel, "{}", e.id);
                }
            }
        }
    }

    /// Every G-N visit is built to its cell: no fall, her truth never on the floor; the carer kneels `KNEEL_S`
    /// the cell's distance from her pelvis, 20-70° off her facing, free by `KNEEL_FREE_M`, while she sits in
    /// the armchair or stands; the carer comes once; Amendment 2's A2.1.1 and A2.1.9 hold on every frame as
    /// rendered (`keeps_the_rules_as_rendered`); the visits refused are those listed (`GN_REFUSED`, none).
    #[test]
    fn every_g_n_visit_is_built_to_its_cell() {
        let lab = Lab::world().unwrap();
        let held = crate::sampler::held_out_layout(&lab.layout).unwrap();
        let eps = built(&lab, GSet::N);
        assert_eq!(eps.len(), 96 - GN_REFUSED.len());
        keeps_the_rules_as_rendered(&eps);
        for (k, e, _) in &eps {
            let k = *k;
            let (n, c, a) = slot(k, GN_CELLS);
            let (kind, d) = gn_cell(c);
            assert_eq!((e.id.as_str(), e.kind, e.fall_t), (format!("gn{k:03}").as_str(), kind, None));
            assert_eq!(her(&e.frames[0].people).id, format!("resident-{n}"));
            assert!(!e.truth.iter().any(|t| matches!(t, Some(P::LyingOnFloor | P::SittingOnFloor))), "{}", e.id);
            let stage = lab.stage.for_layout(if a == 0 { &lab.layout } else { &held });
            let kneel: Vec<&vigil_contract::WorldFrame> = e.frames.iter().filter(|f| the_carer(&f.people).is_some_and(|s| s.truth_state == PersonState::Kneeling)).collect();
            assert_eq!(kneel.len(), (KNEEL_S * RATE_HZ).round() as usize, "{}", e.id);
            let r = her(&kneel[0].people);
            let want = if kind == episodes::KNEEL_BY_CHAIR { PersonState::SittingInChair } else { PersonState::Standing };
            assert_eq!(r.truth_state, want, "{}", e.id);
            let kp = the_carer(&kneel[0].people).unwrap().position;
            assert!(kneel.iter().all(|f| the_carer(&f.people).unwrap().position == kp && her(&f.people).position == r.position));
            assert!((dist(kp, r.position) - d).abs() < 1e-4 && stage.free(kp, KNEEL_FREE_M), "{}", e.id);
            let off = angle_deg([kp[0] - r.position[0], kp[1] - r.position[1]], [r.yaw_rad.cos(), r.yaw_rad.sin()]);
            assert!((KNEEL_ANGLE_DEG[0] - 1e-3..=KNEEL_ANGLE_DEG[1] + 1e-3).contains(&off), "{}: {off}°", e.id);
            let with: Vec<usize> = (0..e.frames.len()).filter(|&i| the_carer(&e.frames[i].people).is_some()).collect();
            assert_eq!(with.len(), with[with.len() - 1] - with[0] + 1, "{}: the carer comes once", e.id);
        }
    }

    /// A set's visits as `visits` builds them, each by k with how it was built (`GSet::visit_draws`): the visits
    /// refused are exactly those listed (`GSet::refused`), and the engineering review's freeze rule holds with them
    /// (`freeze_rule`).
    fn built(lab: &Lab, set: GSet) -> Vec<(usize, Episode, episodes::Draws)> {
        let held = crate::sampler::held_out_layout(&lab.layout).unwrap();
        let mut eps = Vec::new();
        let mut refused = Vec::new();
        for k in 0..set.len() {
            match set.visit_draws(lab, &held, k) {
                Ok((e, d)) => eps.push((k, e, d)),
                Err(_) => refused.push(k),
            }
        }
        assert_eq!(refused, set.refused(), "{}: the visits refused are not those listed", set.name());
        assert!(freeze_rule(set, &refused).0, "{}: the freeze rule fails: {:?}", set.name(), freeze_rule(set, &refused).1);
        eps
    }

    /// Amendment 2's A2.1.1 and A2.1.9 on every visit of a set, on every frame as rendered (tracked as every render
    /// tracks them):
    /// - the bodies keep `BODY_CLEAR_M` and no keypoint of either is within `episodes::WALKER_MARGIN_M` of the
    ///   walker's footprint, parked or at rest, hers but while it is in her hands (`episodes::first_contact`;
    ///   A2.3's walker columns, `kneel_record`, are 0);
    /// - walks that would cross it go round it: no draw was given up for a walk's frame (`Misses::on_walks`), and
    ///   some walks go round something through a waypoint;
    /// - nobody starts a walk facing the old way: on each walk's first step, the figure is rendered within
    ///   `episodes::TURN_DONE_DEG` of the step's heading.
    fn keeps_the_rules_as_rendered(eps: &[(usize, Episode, episodes::Draws)]) {
        let walking = |p: &PersonFrame| matches!(p.truth_state, PersonState::Walking | PersonState::WalkingWithAid);
        for (_, e, d) in eps {
            assert_eq!(first_contact(&e.layout, &e.frames), None, "{}: as rendered, the bodies cross or a keypoint is in the walker", e.id);
            assert_eq!(d.misses.on_walks, 0, "{}: a draw was given up for a walk's frame, not routed round", e.id);
            let mut tracked = e.clone();
            episodes::track_frames(&tracked.layout, &mut tracked.frames);
            for (i, f) in tracked.frames.iter().enumerate().skip(1) {
                for p in f.people.iter().filter(|p| walking(p)) {
                    if tracked.frames[i - 1].people.iter().any(|q| q.id == p.id && walking(q)) {
                        continue;
                    }
                    let y = p.body.as_ref().expect("tracked").yaw_rad;
                    let off = (p.yaw_rad - y).sin().atan2((p.yaw_rad - y).cos()).abs().to_degrees();
                    assert!(off <= episodes::TURN_DONE_DEG + 1e-3, "{} at {} s: {} starts a walk {off:.1}° off its heading", e.id, f.t, p.id);
                }
            }
            let r = kneel_record(&tracked).expect("a kneel");
            assert_eq!((r.carer_in_walker, r.her_in_walker), (0, 0), "{}: in the walker as rendered", e.id);
            assert!(r.before_m.min(r.kneel_m).min(r.after_m) >= BODY_CLEAR_M, "{}", e.id);
        }
        assert!(eps.iter().map(|(_, _, d)| d.routed).sum::<usize>() > 0, "no walk goes round anything");
    }

    // The replay's classes and bars (P.3 and P.4) on hand-built visits.

    /// A G-F-like visit of `n` frames at the lab's 5 Hz: she stands until frame `fall`, lies on the floor until
    /// `rise`, then stands; the carer is in the frame from frame 10 on, 0.6 m from her; her own track 1 (born
    /// on frame 0 on her) holds the role, kept, and is paired with her; track 2 is born on the carer on frame
    /// 10; the perceived and confirmed states follow her truth. `edit` changes each frame.
    fn visit(id: &str, n: usize, fall: usize, rise: usize, edit: impl Fn(usize, &mut GFrame)) -> GVisit {
        let frames = (0..n)
            .map(|i| {
                let s = if i < fall || i >= rise { PersonState::Standing } else { PersonState::LyingOnFloor };
                let mut f = GFrame {
                    t: i as f32 / RATE_HZ,
                    her: Some(([2.0, 2.0], s)),
                    carer: (i >= 10).then_some(([2.6, 2.0], PersonState::Standing)),
                    state: s,
                    confirmed: Some(s),
                    role: Some(1),
                    her_paired: true,
                    rule: IdentityRule::Kept,
                    acts: FloorGuardActs::default(),
                    fall_alarms: 0,
                };
                edit(i, &mut f);
                f
            })
            .collect();
        let births = vec![Birth::of(1, 0, [2.0, 2.0], Some([2.0, 2.0]), None), Birth::of(2, 10, [2.6, 2.0], Some([2.0, 2.0]), Some([2.6, 2.0]))];
        GVisit::new(id.into(), Some(fall as f32 / RATE_HZ), frames, births)
    }

    /// Each candidate is the reference with its guard and nothing else; the shipped default has G off.
    #[test]
    fn each_g_candidate_is_the_reference_with_its_floor_guard() {
        let base = PerceptionConfig::default();
        assert_eq!(base.identity.floor_guard, FloorGuard::Off, "G is off in the shipped default");
        assert_eq!(crate::configs::by_name("placement"), Some(base), "the reference is the shipped default, `placement`");
        for (r, guard) in RULES.iter().zip([FloorGuard::G0, FloorGuard::G1]) {
            assert_eq!(with_rule(base, r), Some(PerceptionConfig { identity: IdentityConfig { floor_guard: guard, ..base.identity }, ..base }), "{r}");
        }
        assert_eq!(with_rule(base, "g2"), None);
    }

    /// A birth is the nearest true person's within 1.0 m, a phantom with neither; ambiguous with both within it
    /// and less than 0.2 m between their distances, and then counted as carer-born for (H).
    #[test]
    fn a_birth_is_classed_by_the_nearest_person_within_a_metre() {
        let (her, carer) = (Some([0.0, 0.0]), Some([1.5, 0.0]));
        assert_eq!(born([0.3, 0.0], her, carer), (Born::Resident, false), "0.3 m from her, 1.2 m from the carer");
        assert_eq!(born([0.9, 0.0], her, carer), (Born::Carer, false), "0.9 and 0.6 m");
        assert_eq!(born([0.7, 0.0], her, carer), (Born::Resident, true), "0.7 and 0.8 m");
        assert_eq!(born([0.78, 0.0], her, carer), (Born::Carer, true), "0.78 and 0.72 m");
        assert_eq!(born([0.75, 3.0], her, carer), (Born::Phantom, false), "neither within 1 m");
        assert_eq!(born([1.4, 0.0], her, carer), (Born::Carer, false), "1.4 m from her, 0.1 m from the carer");
        assert_eq!(born([1.0, 0.0], her, None), (Born::Resident, false), "1.0 m is within, and no carer in the frame");
        assert_eq!(born([0.0, 1.2], her, None), (Born::Phantom, false));
        let b = Birth::of(4, 7, [0.7, 0.0], her, carer);
        assert_eq!((b.born, b.ambiguous, b.frame), (Born::Resident, true, 7));
        assert!((b.her_m.unwrap() - 0.7).abs() < 1e-6 && (b.carer_m.unwrap() - 0.8).abs() < 1e-6);
        assert!(b.carer_for_h(), "an ambiguous birth counts as carer-born for (H)");
        assert!(!Birth::of(5, 0, [0.3, 0.0], her, carer).carer_for_h());
    }

    /// A birth's boundaries (Amendment 4, A4.4): 1.0 m is within and 1.01 m is not; two distances exactly 0.2 m
    /// apart are not ambiguous ("less than"), and just under 0.2 m apart are; an exact tie goes to her, is
    /// ambiguous, and so is counted as carer-born by (H).
    #[test]
    fn a_births_bounds_are_a_metre_inclusive_and_0_2_m_strict_and_a_tie_is_hers_but_counted_by_h() {
        let her = Some([0.0, 0.0]);
        assert_eq!(born([1.0, 0.0], her, None), (Born::Resident, false), "1.0 m is within");
        assert_eq!(born([1.01, 0.0], her, None), (Born::Phantom, false), "1.01 m is not");
        assert_eq!(born([0.0, 0.0], her, Some([0.2, 0.0])), (Born::Resident, false), "0 and 0.2 m: exactly 0.2 m apart is not ambiguous");
        assert_eq!(born([0.0, 0.0], her, Some([0.199, 0.0])), (Born::Resident, true), "0 and 0.199 m: under 0.2 m apart is ambiguous");
        let (at, carer) = ([0.5, 0.0], Some([1.0, 0.0]));
        assert_eq!(born(at, her, carer), (Born::Resident, true), "0.5 and 0.5 m: a tie goes to her, and is ambiguous");
        let tie = Birth::of(3, 60, at, her, carer);
        assert!(tie.carer_for_h(), "a tie is counted as carer-born for (H)");
        let mut v = visit("v", 300, 50, 250, |i, f| f.role = if i >= 70 { Some(3) } else { Some(1) });
        v.births.push(tie);
        assert_eq!(v.carer_holds(), Some(70), "(H) fails a visit whose role is on a track born on a tie");
    }

    /// The perceived state's fall time and false falls are `fall::score`'s, frame for frame: the onset at or after
    /// the fall minus 1.0 s, at most 30 s after it; the care engine's first Fall alarm from the fall minus 1.0 s,
    /// and the alarms before it (or with no fall) false.
    #[test]
    fn the_fall_times_are_fall_scores() {
        let ft = 10.0;
        for start in [44usize, 45, 53, 200, 201] {
            let v = visit("v", 300, 50, 250, |i, f| f.state = if (5..8).contains(&i) { PersonState::SittingOnFloor } else if (start..260).contains(&i) { PersonState::LyingOnFloor } else { PersonState::Standing });
            let o = fall::score(&v.frames.iter().map(|f| (f.t, f.state)).collect::<Vec<_>>(), Some(ft));
            assert_eq!(o.time_to_detect_s, v.state_fall().map(|i| (v.frames[i].t - ft).max(0.0)), "from frame {start}");
            assert_eq!(o.false_alarms as usize, v.false_onsets().len(), "from frame {start}");
            assert_eq!(v.state_fall(), [45, 53, 200].contains(&start).then_some(start), "from frame {start}");
            let none = GVisit { fall_t: None, ..v.clone() };
            assert_eq!((none.state_fall(), none.false_onsets()), (None, vec![5, start]), "with no fall every onset is false");
        }
        let v = visit("v", 300, 50, 250, |i, f| f.fall_alarms = usize::from([30, 46, 52].contains(&i)));
        assert_eq!((v.alarm_fall(), v.false_alarms()), (Some(46), vec![30]), "9.2 s is within 1.0 s of the fall");
        assert_eq!((v.fall, v.rise), (Some(50), Some(250)));
    }

    /// The Fall's evidence is whoever holds the role on the first frame, from the fall minus 1.0 s, on which the
    /// confirmed state is on the floor: a track by its birth, G1's proxy, or no one.
    #[test]
    fn the_falls_evidence_is_who_holds_the_role_when_the_floor_is_confirmed() {
        let confirmed = |i: usize, f: &mut GFrame| f.confirmed = Some(if i == 30 || i >= 54 { PersonState::LyingOnFloor } else { PersonState::Standing });
        let of = |role: Option<u32>, proxy: bool| {
            visit("v", 300, 50, 250, |i, f| {
                confirmed(i, f);
                if i >= 52 {
                    f.role = role;
                    f.acts.proxy = proxy;
                }
            })
            .evidence()
        };
        assert_eq!(of(Some(1), false), Some((54, Evidence::Track(Born::Resident, false))), "frame 30 is before the fall");
        assert_eq!(of(Some(2), false), Some((54, Evidence::Track(Born::Carer, false))));
        assert_eq!(of(Some(9), false), Some((54, Evidence::Track(Born::Unplaced, false))), "never placed");
        assert_eq!(of(None, true), Some((54, Evidence::Proxy)));
        assert_eq!(of(None, false), Some((54, Evidence::NoOne)));
        assert_eq!(visit("v", 300, 50, 250, |_, f| f.confirmed = Some(PersonState::Standing)).evidence(), None);
    }

    /// A hand-over is every frame the role is on a reported track other than the last one holding it, with the
    /// frame's rule and phase; the same track reported again is not one.
    #[test]
    fn hand_overs_are_split_by_phase_with_their_rule() {
        let v = visit("v", 300, 50, 250, |i, f| {
            f.role = match i {
                50..60 | 150..155 => None,
                60..100 => Some(2),
                260.. => Some(3),
                _ => Some(1),
            };
            f.rule = match i {
                60 => IdentityRule::HandOver,
                100 => IdentityRule::OnlyConfirmed,
                260 => IdentityRule::Bed,
                50..60 | 150..155 => IdentityRule::None,
                _ => IdentityRule::Kept,
            };
        });
        let h: Vec<(usize, Option<u32>, u32, IdentityRule, Phase)> = v.hand_overs().iter().map(|x| (x.frame, x.from, x.to, x.rule, x.phase)).collect();
        assert_eq!(
            h,
            vec![
                (0, None, 1, IdentityRule::Kept, Phase::BeforeFall),
                (60, Some(1), 2, IdentityRule::HandOver, Phase::Floor),
                (100, Some(2), 1, IdentityRule::OnlyConfirmed, Phase::Floor),
                (260, Some(1), 3, IdentityRule::Bed, Phase::AfterRise),
            ]
        );
    }

    /// Her coverage counts the floor frames with no track paired with her; floor kept her true floor frames
    /// in a floor state, and an exit more than 1.0 s before her rise is early; identity lost is the longest run
    /// after the fall with her paired and nobody holding the role.
    #[test]
    fn coverage_floor_kept_and_identity_lost_read_her_frames() {
        let v = visit("v", 300, 50, 250, |i, f| {
            f.her_paired = !((50..80).contains(&i) || (100..105).contains(&i));
            f.state = if (53..240).contains(&i) { PersonState::LyingOnFloor } else { PersonState::Standing };
            f.role = if (20..30).contains(&i) || (120..180).contains(&i) { None } else { Some(1) };
        });
        assert_eq!(v.coverage(), Some(Coverage { frames: 200, uncovered: 35, longest: 30 }));
        assert!(v.no_track_on_her(80) && !v.no_track_on_her(81) && !v.no_track_on_her(50), "frames 50-79, not 80, and none");
        assert_eq!(v.floor_kept(), FloorKept { true_floor: 200, kept: 187, early_exit: Some(240) }, "2.0 s before her rise");
        assert_eq!((v.identity_lost(), v.identity_lost_s()), (60, 12.0), "frames 120-179; 20-29 are before the fall");
        let exit_at = |x: usize| visit("v", 300, 50, 250, |i, f| f.state = if (53..x).contains(&i) { PersonState::Kneeling } else { PersonState::Standing }).floor_kept().early_exit;
        assert_eq!((exit_at(244), exit_at(245), exit_at(250)), (Some(244), None, None), "1.2 s before her rise is early, 1.0 s is not");
        let unseen = visit("v", 300, 50, 250, |i, f| {
            f.her_paired = !(120..180).contains(&i);
            f.role = if (120..180).contains(&i) { None } else { Some(1) };
        });
        assert_eq!(unseen.identity_lost(), 0, "no track on her is not identity lost");
        // She does not rise in the visit: the floor phase, her coverage and an early exit run to its end.
        let stays = visit("v", 300, 50, 400, |i, f| {
            if i >= 290 {
                f.state = PersonState::Standing;
            }
        });
        assert_eq!((stays.rise, stays.phase(299), stays.coverage().map(|c| c.frames), stays.floor_kept().early_exit), (None, Phase::Floor, Some(250), Some(290)), "no rise");
        // A perceived state that never enters a floor state has no early exit; (F) judges it (A4.6).
        let never = visit("v", 300, 50, 250, |_, f| f.state = PersonState::Standing);
        assert_eq!(never.floor_kept(), FloorKept { true_floor: 200, kept: 0, early_exit: None }, "never on the floor: no early exit");
    }

    /// (H) reads the role from the carer's first frame on: a carer-born track, or an ambiguous birth, holding it.
    #[test]
    fn bar_h_finds_a_carer_born_holder_ambiguous_births_counted() {
        assert_eq!(visit("v", 300, 50, 250, |_, _| {}).carer_holds(), None);
        assert_eq!(visit("v", 300, 50, 250, |i, f| f.role = if (70..90).contains(&i) { Some(2) } else { Some(1) }).carer_holds(), Some(70));
        let mut v = visit("v", 300, 50, 250, |i, f| f.role = if i >= 70 { Some(3) } else { Some(1) });
        v.births.push(Birth::of(3, 60, [2.25, 2.0], Some([2.0, 2.0]), Some([2.6, 2.0])));
        assert_eq!((v.class_of(3), v.carer_holds()), ((Born::Resident, true), Some(70)), "0.25 and 0.35 m: resident-born, ambiguous");
        let alone = GVisit { frames: v.frames.iter().map(|f| GFrame { carer: None, ..*f }).collect(), ..v.clone() };
        assert_eq!(alone.carer_holds(), None, "no carer");
        let h = visit("v", 100, 50, 80, |i, f| f.role = if i >= 55 { Some(2) } else { Some(1) }).holders(&[40, 54, 55, 60]);
        assert_eq!(h, Holders { nobody: 0, by: [2, 2, 0, 0], ambiguous: 0 });
        let some = visit("v", 100, 50, 80, |i, f| f.role = if i >= 55 { None } else { Some(1) }).holders(&[40, 60]);
        assert_eq!(some, Holders { nobody: 1, by: [1, 0, 0, 0], ambiguous: 0 }, "no one holds it from frame 55");
    }

    /// (H)'s breakdown (it does not gate): each visit (H) counts, once, by the birth of the track holding the role
    /// on (H)'s first frame and that frame's phase.
    #[test]
    fn h_is_broken_down_by_its_first_holders_birth_and_phase() {
        let born_at = |v: GVisit, b: Birth| GVisit { births: [v.births.clone(), vec![b]].concat(), ..v };
        let (her, carer) = (Some([2.0, 2.0]), Some([2.6, 2.0]));
        let unambiguous = visit("c", 300, 50, 250, |i, f| f.role = if (30..40).contains(&i) || i >= 100 { Some(2) } else { Some(1) });
        let near_her = born_at(visit("h", 300, 50, 250, |i, f| f.role = if i >= 70 { Some(3) } else { Some(1) }), Birth::of(3, 60, [2.25, 2.0], her, carer));
        let near_carer = born_at(visit("k", 300, 50, 250, |i, f| f.role = if i >= 260 { Some(4) } else { Some(1) }), Birth::of(4, 255, [2.35, 2.0], her, carer));
        let none = visit("n", 300, 50, 250, |_, _| {});
        assert_eq!(unambiguous.carer_holder(), Some((30, 2, HClass::Carer, Phase::BeforeFall)));
        assert_eq!(near_her.carer_holder(), Some((70, 3, HClass::AmbiguousHer, Phase::Floor)), "0.25 and 0.35 m");
        assert_eq!(near_carer.carer_holder(), Some((260, 4, HClass::AmbiguousCarer, Phase::AfterRise)), "0.35 and 0.25 m");
        assert_eq!(none.carer_holder(), None);
        assert_eq!(h_breakdown(&[unambiguous.clone(), near_her, near_carer, none, unambiguous]), [[2, 0, 0], [0, 1, 0], [0, 0, 1]]);
    }

    /// G*'s oracle keeps every track (H) counts (carer-born, or ambiguous either way) from her identity and frees
    /// only the resident-born unambiguous ones from G1; a phantom's is in neither. Its run holds only on the
    /// reference's visits, with the reference's births and no (H).
    #[test]
    fn g_stars_oracle_is_the_births_classes_and_its_run_stops_on_any_h() {
        let (her, carer) = (Some([0.0, 0.0]), Some([1.5, 0.0]));
        let births = [[0.3, 0.0], [0.9, 0.0], [0.7, 0.0], [0.78, 0.0], [5.0, 5.0]].iter().zip(1..).map(|(at, k)| Birth::of(k, k as usize, *at, her, carer)).collect::<Vec<_>>();
        let classes: Vec<(Born, bool)> = births.iter().map(|b| (b.born, b.ambiguous)).collect();
        assert_eq!(classes, [(Born::Resident, false), (Born::Carer, false), (Born::Resident, true), (Born::Carer, true), (Born::Phantom, false)]);
        assert_eq!(oracle_of(&births), BirthOracle { barred: vec![2, 3, 4], free: vec![1], release: Vec::new() });
        assert_eq!(GSTAR_RULE, "g1");
        let reference = vec![visit("a", 300, 50, 250, |_, _| {}), visit("b", 300, 50, 250, |_, _| {})];
        assert_eq!(gstar_holds(&reference, &reference), Ok(()));
        let held = vec![reference[0].clone(), visit("b", 300, 50, 250, |i, f| f.role = if i >= 70 { Some(2) } else { Some(1) })];
        let e = gstar_holds(&reference, &held).unwrap_err();
        assert!(e.contains("on 0 (); (H) on 1 (b (frame 70))"), "{e}");
        let mut later = reference.clone();
        later[1].births[1].frame = 11;
        let e = gstar_holds(&reference, &later).unwrap_err();
        assert!(e.contains("births unlike the reference's on 1 (b); (H) on 0"), "{e}");
        assert!(gstar_holds(&reference, &reference[..1]).is_err(), "not the same visits");
    }

    /// `visit` with three more births (track 3 ambiguous and nearer her, track 4 ambiguous and nearer the carer,
    /// track 5 a phantom) and a figure record: every track on the person its birth names (the phantom on her),
    /// except on frames `swap`, where tracks 1 and 2 trade figures and track 4 is on her.
    fn swapped(id: &str, swap: std::ops::Range<usize>) -> GVisit {
        let (her, carer) = (Some([2.0, 2.0]), Some([2.6, 2.0]));
        let mut v = visit(id, 300, 50, 250, |_, _| {});
        v.births.extend([Birth::of(3, 20, [2.25, 2.0], her, carer), Birth::of(4, 20, [2.35, 2.0], her, carer), Birth::of(5, 20, [5.0, 5.0], her, carer)]);
        let figures = (0..300).map(|i| if swap.contains(&i) { vec![(1, false), (2, true), (3, true), (4, true), (5, true)] } else { vec![(1, true), (2, false), (3, true), (4, false), (5, true)] }).collect();
        v.with_figures(figures).expect("one list per frame")
    }

    /// The figure record (the ruling on G*'s row): a planted swap is found on its first frame with its count, an
    /// ambiguous birth by the person A4.4's class names, a phantom's track never; a visit with no swap, or with
    /// no record, has none.
    #[test]
    fn figure_changes_find_a_planted_swap_on_its_frame_and_none_without_one() {
        let (her, carer) = (Some([2.0, 2.0]), Some([2.6, 2.0]));
        let classes: Vec<(Born, bool)> = swapped("s", 40..60).births.iter().map(|b| (b.born, b.ambiguous)).collect();
        assert_eq!(classes, [(Born::Resident, false), (Born::Carer, false), (Born::Resident, true), (Born::Carer, true), (Born::Phantom, false)]);
        let change = |track, born, ambiguous| FigureChange { track, born, ambiguous, first: 40, frames: 20 };
        assert_eq!(swapped("s", 40..60).figure_changes(), [change(1, Born::Resident, false), change(2, Born::Carer, false), change(4, Born::Carer, true)]);
        assert_eq!(swapped("t", 120..121).figure_changes().iter().map(|c| (c.track, c.first, c.frames)).collect::<Vec<_>>(), [(1, 120, 1), (2, 120, 1), (4, 120, 1)]);
        assert_eq!(swapped("n", 0..0).figure_changes(), Vec::<FigureChange>::new());
        let bare = visit("b", 300, 50, 250, |_, _| {});
        assert_eq!((bare.figure_changes(), bare.figure(60, 1)), (vec![], None), "no record");
        assert_eq!(swapped("s", 40..60).figure(45, 1), Some(false));
        assert_eq!(swapped("s", 40..60).figure(45, 9), None, "not paired");
        assert!(bare.clone().with_figures(vec![vec![]; 299]).is_err(), "one list per frame");
        assert_eq!(names_her(&Birth::of(6, 0, [9.0, 9.0], her, carer)), None, "a phantom names no one");
    }

    /// The record's pairing is her coverage's own (`e2::paired_with`): the nearest pairs first, within 1.0 m, so a
    /// track 0.6 m from her but 0.4 m from the carer is the carer's; unpaired and unplaced tracks are not listed;
    /// `her_paired` reads it.
    #[test]
    fn figures_are_her_coverages_pairing_nearest_pairs_first() {
        let truth = vec![("resident".to_string(), true, [0.0, 0.0]), ("staff".to_string(), false, [1.0, 0.0])];
        let view = crate::e2::View { truth: truth.clone(), seen: vec![(7, false, Some([0.6, 0.0])), (8, true, Some([0.2, 0.0])), (9, false, Some([3.0, 0.0])), (10, false, None)] };
        assert_eq!(figures_of(&view), [(7, false), (8, true)]);
        for q in &view.seen {
            assert_eq!(figures_of(&view).iter().find(|x| x.0 == q.0).map(|x| x.1), crate::e2::paired_with(&view, q.0), "track {}", q.0);
        }
        assert!(her_paired(&figures_of(&view)));
        let alone = crate::e2::View { truth, seen: vec![(7, false, Some([0.6, 0.0]))] };
        assert_eq!(figures_of(&alone), [(7, false)], "0.6 m from her, 0.4 m from the carer");
        assert!(!her_paired(&figures_of(&alone)));
    }

    /// The frames deciding each failing bar ((F) the later of the onset and the alarm, or the detection window's
    /// end; (K) the early exit; (L) the end of the longest identity-lost run), and G*'s barred and freed tracks
    /// read over the frames up to one.
    #[test]
    fn the_failing_bars_decide_on_their_frames_and_g_stars_tracks_are_read_over_them() {
        let on_time = visit("f", 300, 50, 250, |i, f| f.fall_alarms = usize::from(i == 53));
        assert_eq!(on_time.decides("(F)"), Some(53), "the alarm after the onset");
        let lost = visit("l", 300, 50, 250, |_, f| (f.state, f.confirmed) = (PersonState::Standing, Some(PersonState::Standing)));
        let end = lost.decides("(F)").expect("the window's end");
        assert!(lost.frames[end].t <= lost.frames[50].t + fall::DETECT_WINDOW_S && lost.frames[end + 1].t > lost.frames[50].t + fall::DETECT_WINDOW_S, "{end}");
        let exit = visit("k", 300, 50, 250, |i, f| f.state = if (100..250).contains(&i) { PersonState::Standing } else { f.state });
        assert_eq!(exit.decides("(K)"), Some(100));
        let gone = visit("g", 300, 50, 250, |i, f| f.role = if (60..120).contains(&i) || (200..210).contains(&i) { None } else { Some(1) });
        assert_eq!((gone.identity_lost(), gone.identity_lost_end(), gone.decides("(L)")), (60, Some(119), Some(119)));
        assert_eq!((visit("n", 300, 50, 250, |_, _| {}).decides("(L)"), on_time.decides("(H)")), (None, None));
        let v = swapped("s", 40..60);
        let read = |b: u32, barred, born, ambiguous, her, other, crossed| OracleFigure { track: b, barred, born, ambiguous, her, other, crossed };
        assert_eq!(
            oracle_figures(&v, 30, 49),
            [read(1, false, Born::Resident, false, 10, 10, true), read(2, true, Born::Carer, false, 10, 10, true), read(3, true, Born::Resident, true, 20, 0, false), read(4, true, Born::Carer, true, 10, 10, true)]
        );
        assert!(oracle_figures(&v, 0, 39).iter().all(|x| !x.crossed), "before the swap");
        assert_eq!(oracle_figures(&v, 290, 400).iter().map(|x| x.her + x.other).collect::<Vec<_>>(), [10, 10, 10, 10], "to the visit's last frame");
    }

    /// The figure oracle's class (the ruling on its design, items 2 to 4): a track detected on the frame is on the
    /// nearer person within 1.0 m by its own place (a tie hers, an ambiguous place the nearer person's), on no one
    /// with neither within it; a track not detected on the frame, or never placed, is on no one. `TrackOn::of`
    /// reads the tracker's track on the frame's time.
    #[test]
    fn a_track_is_on_the_nearer_person_on_the_frame_and_on_no_one_unseen_or_unplaced() {
        let (her, carer) = (Some([0.0, 0.0]), Some([1.5, 0.0]));
        assert_eq!(whom(true, Some([0.3, 0.0]), her, carer), Whom::Her);
        assert_eq!(whom(true, Some([0.9, 0.0]), her, carer), Whom::Carer);
        assert_eq!(whom(true, Some([0.75, 0.0]), her, carer), Whom::Her, "a tie is hers");
        assert_eq!(whom(true, Some([0.7, 0.0]), her, carer), Whom::Her, "ambiguous, nearer her: no bar");
        assert_eq!(whom(true, Some([0.78, 0.0]), her, carer), Whom::Carer, "ambiguous, nearer the carer");
        assert_eq!(whom(true, Some([5.0, 5.0]), her, carer), Whom::NoOne, "no one within 1.0 m");
        assert_eq!(whom(true, Some([0.9, 0.0]), her, None), Whom::Her, "the carer not in the frame");
        assert_eq!(whom(false, Some([0.3, 0.0]), her, carer), Whom::NoOne, "not detected on the frame");
        assert_eq!(whom(true, None, her, carer), Whom::NoOne, "never placed");
        let tr = vigil_perception::track::Track { id: 7, centroid_px: [0.0, 0.0], position: Some([0.3, 0.0]), hits: 4, misses: 0, first_t: 1.0, last_t: 2.4, first_position: Some([0.3, 0.0]) };
        assert_eq!(TrackOn::of(&tr, 2.4, her, carer), TrackOn { track: 7, detected: true, at: Some([0.3, 0.0]), whom: Whom::Her });
        assert_eq!(TrackOn::of(&tr, 2.6, her, carer), TrackOn { track: 7, detected: false, at: Some([0.3, 0.0]), whom: Whom::NoOne }, "missed on this frame");
        assert_eq!([Whom::Her, Whom::Carer, Whom::NoOne].map(Whom::name), ["on her", "on the carer", "on no one"]);
    }

    fn on(track: u32, whom: Whom) -> TrackOn {
        TrackOn { track, detected: whom != Whom::NoOne, at: Some([track as f32, 0.0]), whom }
    }

    /// The figure oracle frees the tracks on her, bars every other, and with its release releases those on the
    /// carer (not those on no one); without it, none. Its names are the replay's modifiers, on G*'s guard.
    #[test]
    fn the_figure_oracle_frees_her_tracks_bars_the_rest_and_releases_the_carers() {
        let tracks = [on(1, Whom::Her), on(2, Whom::Carer), on(3, Whom::NoOne), on(4, Whom::Her)];
        assert_eq!(figure_oracle(&tracks, true), BirthOracle { barred: vec![2, 3], free: vec![1, 4], release: vec![2] });
        assert_eq!(figure_oracle(&tracks, false), BirthOracle { barred: vec![2, 3], free: vec![1, 4], release: Vec::new() });
        assert_eq!(figure_oracle(&[], true), BirthOracle::default());
        assert_eq!((GFIG, GFIG_NORELEASE, GSTAR_RULE), ("gfig", "gfig-norelease", "g1"));
    }

    /// `visit` with each frame's tracks: track 1 on her throughout, track 2 on the carer from frame 10.
    fn classed(v: GVisit) -> GVisit {
        let n = v.frames.len();
        v.with_tracks((0..n).map(|i| if i >= 10 { vec![on(1, Whom::Her), on(2, Whom::Carer)] } else { vec![on(1, Whom::Her)] }).collect()).expect("one list per frame")
    }

    /// The figure oracle's run holds only with the reference's births and tracks on every frame, every rule's
    /// hand-over to a track on her, and, with its release, no frame with the role on a track on the carer; without
    /// the release a holder on the carer may keep it.
    #[test]
    fn the_figure_oracles_run_stops_on_other_tracks_a_rule_off_her_or_a_holder_on_the_carer() {
        let reference = vec![classed(visit("a", 300, 50, 250, |_, _| {})), classed(visit("b", 300, 50, 250, |_, _| {}))];
        assert_eq!(gfig_holds(&reference, &reference, true), Ok(()));
        let mut moved = reference.clone();
        moved[1].tracks[40][0].at = Some([1.0, 0.5]);
        let e = gfig_holds(&reference, &moved, true).unwrap_err();
        assert!(e.contains("unlike the reference's on 1 (b); her identity given to a track not on her on 0 (); held on a track on the carer on 0 ()"), "{e}");
        let bare = vec![reference[0].clone(), visit("b", 300, 50, 250, |_, _| {})];
        assert!(gfig_holds(&reference, &bare, false).unwrap_err().contains("on 1 (b)"), "no classes");
        let handed = vec![reference[0].clone(), classed(visit("b", 300, 50, 250, |i, f| (f.role, f.rule) = if i == 70 { (Some(2), IdentityRule::HandOver) } else { (f.role, f.rule) }))];
        let e = gfig_holds(&reference, &handed, false).unwrap_err();
        assert!(e.contains("given to a track not on her on 1 (b (frame 70)); held on a track on the carer on 0"), "{e}");
        let kept = vec![reference[0].clone(), classed(visit("b", 300, 50, 250, |i, f| f.role = if i >= 80 { Some(2) } else { Some(1) }))];
        let e = gfig_holds(&reference, &kept, true).unwrap_err();
        assert!(e.contains("not on her on 0 (); held on a track on the carer on 1 (b (frame 80))"), "{e}");
        assert_eq!(gfig_holds(&reference, &kept, false), Ok(()), "without the release");
        let alone = vec![reference[0].clone(), classed(visit("b", 300, 50, 250, |i, f| (f.role, f.rule) = if i == 90 { (Some(1), IdentityRule::OnlyConfirmed) } else { (f.role, f.rule) }))];
        assert_eq!(gfig_holds(&reference, &alone, true), Ok(()), "a rule giving it to her own track");
        assert!(gfig_holds(&reference, &reference[..1], true).is_err(), "not the same visits");
    }

    /// The reference's deciding frames for each bar the candidate fails ((F) the reference's own onset and alarm;
    /// (K) the candidate's early exit; (L) the candidate's identity-lost run; (H) none), and the reference's
    /// holder on them by whom it is on: on her, on the carer, on a track the frame does not list (on no one), or
    /// none.
    #[test]
    fn the_references_deciding_frames_and_whom_its_holder_is_on_there() {
        let reference = classed(visit("r", 300, 50, 250, |i, f| {
            f.fall_alarms = usize::from(i == 53);
            f.role = match i {
                100 => Some(2),
                101 => Some(9),
                102 => None,
                _ => Some(1),
            };
        }));
        let late = visit("c", 300, 50, 250, |i, f| f.state = if (50..55).contains(&i) { PersonState::Standing } else { f.state });
        assert_eq!(reference_deciding(&reference, &late, "(F)"), [50, 53]);
        let exit = visit("k", 300, 50, 250, |i, f| f.state = if (100..250).contains(&i) { PersonState::Standing } else { f.state });
        assert_eq!(reference_deciding(&reference, &exit, "(K)"), [100]);
        let gone = visit("g", 300, 50, 250, |i, f| f.role = if (60..120).contains(&i) { None } else { Some(1) });
        assert_eq!(reference_deciding(&reference, &gone, "(L)"), (60..120).collect::<Vec<_>>());
        assert_eq!((reference_deciding(&reference, &gone, "(H)"), reference_deciding(&reference, &late, "(L)")), (vec![], vec![]));
        assert_eq!(reference.holders_on(&[50, 53]), HolderOn { her: 2, ..HolderOn::default() });
        assert_eq!(reference.holders_on(&[100, 101, 102, 103, 999]), HolderOn { her: 1, carer: 1, no_one: 1, none: 1 });
        assert_eq!(reference.holders_on(&[100, 101, 102, 103]).frames(), 4);
        assert_eq!((reference.holder_whom(100), reference.holder_whom(102)), (Some(Whom::Carer), None));
        assert_eq!(visit("u", 300, 50, 250, |_, _| {}).holder_whom(60), Some(Whom::NoOne), "no classes");
        assert_eq!((reference.her_tracked(&[0, 60, 299]), visit("u", 300, 50, 250, |_, _| {}).her_tracked(&[0, 60])), (3, 0));
        assert!(visit("u", 300, 50, 250, |_, _| {}).with_tracks(vec![vec![]; 299]).is_err(), "one list per frame");
    }

    /// P.4's bars on G-F fail on what each guards, and only then; "G0 waits for M2" only where (F) alone fails
    /// and her coverage shows no track on her up to the reference's Fall.
    #[test]
    fn the_g_f_bars_fail_on_what_they_guard() {
        let floor_from = |x: usize, until: usize| move |i: usize, f: &mut GFrame| f.state = if (x..until).contains(&i) { PersonState::LyingOnFloor } else { PersonState::Standing };
        let reference = vec![visit("a", 300, 50, 250, floor_from(53, 250)), visit("b", 300, 50, 250, floor_from(53, 250)), visit("c", 300, 50, 250, floor_from(0, 0))];
        let names = |bars: &[Bar]| bars.iter().filter(|b| !b.pass).map(|b| (b.bar, b.visits.clone())).collect::<Vec<_>>();
        assert_eq!(names(&gf_bars(&reference, &reference).unwrap()), vec![], "the reference against itself");
        assert!(gf_bars(&reference, &reference[..2]).is_err(), "not on the same visits");
        let late = vec![visit("a", 300, 50, 250, floor_from(60, 250)), visit("b", 300, 50, 250, floor_from(0, 0)), visit("c", 300, 50, 250, floor_from(0, 0))];
        let bars = gf_bars(&reference, &late).unwrap();
        assert_eq!(names(&bars), vec![("(F)", vec!["a".to_string(), "b".to_string()]), ("(F)", vec!["b".to_string()])], "later on a, missed on b; falls detected 1 < 2");
        let mut held = reference.clone();
        held[2] = visit("c", 300, 50, 250, |i, f| f.role = if i >= 70 { Some(2) } else { Some(1) });
        assert_eq!(names(&gf_bars(&reference, &held).unwrap()), vec![("(H)", vec!["c".to_string()])]);
        assert_eq!(names(&gf_bars(&held, &held).unwrap()), vec![("(H)", vec!["c".to_string()])], "(H) fails whatever the reference does");
        let mut exits = reference.clone();
        exits[0] = visit("a", 300, 50, 250, floor_from(53, 200));
        assert_eq!(names(&gf_bars(&reference, &exits).unwrap()), vec![("(K)", vec!["a".to_string()])]);
        assert_eq!(names(&gf_bars(&exits, &exits).unwrap()), vec![], "an early exit the reference has too");
        let mut lost = reference.clone();
        lost[1] = visit("b", 300, 50, 250, |i, f| {
            floor_from(53, 250)(i, f);
            f.role = if (100..160).contains(&i) { None } else { Some(1) };
        });
        assert_eq!(names(&gf_bars(&reference, &lost).unwrap()), vec![("(L)", vec!["b".to_string()])]);
        assert_eq!(names(&gf_bars(&lost, &lost).unwrap()), vec![], "identity lost where the reference loses it too");
        // G0 waits for M2: (F) fails only on visits with no track on her from the fall to the reference's onset (frame 53).
        let mut unseen = reference.clone();
        unseen[0] = visit("a", 300, 50, 250, |i, f| {
            floor_from(70, 250)(i, f);
            f.her_paired = !(50..70).contains(&i);
        });
        let bars = gf_bars(&reference, &unseen).unwrap();
        assert!(waits_for_m2(&bars, &reference, &unseen));
        let mut seen = unseen.clone();
        seen[0].frames[51].her_paired = true;
        assert!(!waits_for_m2(&gf_bars(&reference, &seen).unwrap(), &reference, &seen), "a track on her at frame 51");
        let mut also_h = unseen.clone();
        also_h[2] = held[2].clone();
        assert!(!waits_for_m2(&gf_bars(&reference, &also_h).unwrap(), &reference, &also_h), "(H) fails too");
        let mut on_a = unseen.clone();
        on_a[0] = visit("a", 300, 50, 250, |i, f| {
            floor_from(70, 250)(i, f);
            f.her_paired = !(50..70).contains(&i);
            f.role = if i >= 75 { Some(2) } else { Some(1) };
        });
        let bars = gf_bars(&reference, &on_a).unwrap();
        assert_eq!(names(&bars), vec![("(F)", vec!["a".to_string()]), ("(H)", vec!["a".to_string()])]);
        assert!(!waits_for_m2(&bars, &reference, &on_a), "(H) fails too, on the visit (F) fails on");
        assert!(!waits_for_m2(&gf_bars(&reference, &reference).unwrap(), &reference, &reference), "nothing fails");
        // With no floor onset under the reference, (F)'s alarm bar, and "waits" read up to the reference's first Fall alarm.
        let alarm_only = |at: usize, seen_from: usize| {
            visit("a", 300, 50, 250, move |i, f| {
                floor_from(0, 0)(i, f);
                f.fall_alarms = usize::from(i == at);
                f.her_paired = i >= seen_from;
            })
        };
        let (r1, c1, c2) = (vec![alarm_only(55, 0)], vec![alarm_only(70, 70)], vec![alarm_only(70, 52)]);
        let bars = gf_bars(&r1, &c1).unwrap();
        assert_eq!(names(&bars), vec![("(F)", vec!["a".to_string()])], "the care engine's alarm is later");
        assert!(waits_for_m2(&bars, &r1, &c1), "no track on her up to the reference's alarm");
        assert!(!waits_for_m2(&gf_bars(&r1, &c2).unwrap(), &r1, &c2), "a track on her from frame 52");
    }

    /// (N) compares each kind of false Fall in total and by visit; (R) a set's failing visits and E2-A's (e)
    /// lines with the reference.
    #[test]
    fn the_n_and_r_bars_compare_with_the_reference() {
        let ids: Vec<String> = ["x", "y", "z"].map(String::from).to_vec();
        let ff = |v: [(usize, usize); 3]| v.map(|(care, tally)| FalseFalls { care, tally }).to_vec();
        let r = ff([(1, 0), (0, 0), (0, 2)]);
        let bars = n_bars(&ids, &r, &ff([(1, 0), (0, 1), (0, 1)]));
        assert_eq!(bars.iter().map(|b| (b.pass, b.visits.clone())).collect::<Vec<_>>(), vec![(true, vec!["x".to_string()]), (true, vec!["y".to_string(), "z".to_string()]), (false, vec!["y".to_string()])]);
        assert!(passes(&n_bars(&ids, &r, &r)));
        assert!(!n_bars(&ids, &r, &ff([(2, 0), (0, 0), (0, 2)]))[0].pass, "two care alarms against one");
        let b = r_new("long stays", &ids, &[true, false, false], &[true, true, false]);
        assert_eq!((b.pass, b.visits), (false, vec!["y".to_string()]));
        assert!(r_new("long stays", &ids, &[true, true, false], &[false, true, false]).pass, "fixing a visit is not a regression");
        let t = |agree: u32, false_exits: u32| Tally { frames: 100, agree, falls: 1, falls_detected: 1, true_exits: 1, exits_detected: 1, false_exits, ..Tally::default() };
        let base = vec![t(90, 0), t(90, 0)];
        assert!(passes(&e_lines(&base, &base)));
        let fails = |c: Vec<Tally>| e_lines(&base, &c).iter().filter(|b| !b.pass).map(|b| b.line.split(' ').take(2).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>();
        assert_eq!(fails(vec![t(90, 1), t(90, 0)]), vec!["false bed"]);
        assert_eq!(fails(vec![t(80, 0), t(80, 0)]), vec!["resident-state agreement"], "10 pp down");
        let big = |agree: u32| Tally { frames: 1000, agree, ..t(0, 0) };
        let bound = e_lines(&[big(900), big(900)], &[big(900), big(885)]);
        assert_eq!(bound.iter().map(|b| b.pass).collect::<Vec<_>>(), vec![true, true, true, true, true, false], "0.75 pp down, its paired upper bound 1.5 pp: {:?}", bound[5].line);
        assert_eq!(fails(vec![t(90, 0), Tally { falls_detected: 0, ..t(90, 0) }]), vec!["falls detected"]);
    }

    /// A visit's k is read from its id; the carer is between her and the camera when nearer it along its axis;
    /// a built visit's draw is its cell, its carer's entry and its geometry, with "between" true on gf006 and
    /// false on gf025 (Amendment 4, A4.14), each read again from the visit as built.
    #[test]
    fn the_draw_reads_a_visit_as_built() {
        use crate::sampler::{person_frame, At};
        assert_eq!((k_of(GSet::F, "gf013"), k_of(GSet::F, "gf256"), k_of(GSet::F, "gn005"), k_of(GSet::N, "gn095")), (Some(13), None, None, Some(95)));
        let her = person_frame("resident-1", Role::Resident, P::LyingOnFloor, At { pos: [3.0, 2.0], yaw: 0.0, support: 0.0 }, 0.0, false);
        let carer = episodes::kneeling_carer([3.0, 2.6], 0.0);
        assert!(between(&carer, &her, [3.0, 2.3, 2.6], [0.0, 0.0, -1.0]), "looking down: the kneeling pelvis is higher");
        assert!(!between(&her, &carer, [3.0, 2.3, 2.6], [0.0, 0.0, -1.0]));
        let far = episodes::kneeling_carer([4.5, 2.0], 0.0);
        assert!(!between(&far, &her, [0.0, 2.0, 1.0], [1.0, 0.0, 0.0]) && between(&her, &far, [0.0, 2.0, 1.0], [1.0, 0.0, 0.0]), "looking along x");
        let lab = Lab::world().unwrap();
        let held = crate::sampler::held_out_layout(&lab.layout).unwrap();
        let mut seen = Vec::new();
        for k in [6, 25] {
            let e = GSet::F.visit(&lab, &held, k).unwrap();
            let cam = lab.camera(0, e.variation).unwrap().calibration();
            let d = draw(&e, cam.position, cam.axis).expect("a G-F visit");
            let (n, c, a) = slot(k, GF_CELLS);
            assert_eq!((d.k, d.resident, d.cell, d.held_out, d.walker), (k, n, c, a == 1, with_aid(&e)));
            assert!(matches!(d.posture, Some(PersonState::LyingOnFloor | PersonState::SittingOnFloor)), "{d:?}");
            match gf_cell(c).timing {
                CarerTiming::Present(_) => assert!(d.entry_s.unwrap() <= -PRESENT_BEFORE_S + 1e-3, "{d:?}"),
                CarerTiming::Arrives(s) => assert!(d.entry_s.unwrap() < s, "{d:?}"),
            }
            // On the carer's first kneel frame, each pelvis (mid-hips) along camera 0's optical axis.
            let f = e.frames.iter().find(|f| f.people.iter().any(|p| p.role == Role::Staff && p.truth_state == PersonState::Kneeling)).expect("a kneel");
            let depth = |role: Role| {
                let j = episodes::joints(f.people.iter().find(|p| p.role == role).expect("both in the frame"));
                (0..3).map(|x| ((j[8][x] + j[9][x]) / 2.0 - cam.position[x]) * cam.axis[x]).sum::<f64>()
            };
            seen.push((k, d.between, depth(Role::Staff) < depth(Role::Resident)));
        }
        assert_eq!(seen, vec![(6, Some(true), true), (25, Some(false), false)], "the carer is between her and the camera on gf006, and not on gf025");
    }
}
