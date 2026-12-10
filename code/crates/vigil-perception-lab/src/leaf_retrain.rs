//! Part E of the leaf retrain's pre-registration
//! (docs/results/perception_leaf_retrain_preregistration.md §5): the 2 × 2
//! of model (M0, the deployed INT8; M1, the retrained one) and
//! post-processing (P0, the `Perceiver` at its defaults; P1, N-44's fix,
//! `vigil_perception::n44_fix`). Its fresh sets (E.3), the pins it scores
//! against (E.9 step 5), its measures (E.4) and its decision (E.5).
//! vigil_perception_eval `--part-e-render` and `--part-e-score` run it on
//! the product path; nothing here renders or runs a model.

use crate::door_leaf::{self, Counts, Door, Seen};
use crate::episodes::{bathroom_visit_scripted, Companion, Episode, Transitions, VisitScript, VISIT_STAY_S};
use crate::metrics::SAME_PERSON_M;
use crate::stage::Lab;
use crate::validation::Tally;
use rand::SeedableRng;
use rand_chacha::ChaCha8Rng;
use vigil_body::CharacterId;
use vigil_contract::door::{DOOR_CLOSED_RAD, DOOR_OPEN_RAD};
use vigil_contract::PerceivedPosture;
use vigil_core::state::{PersonState, Role};
use vigil_day::residents::BathDoorHabit;
use vigil_perception::PlacedBy;

/// The registration, repository-relative.
pub const REGISTRATION: &str = "docs/results/perception_leaf_retrain_preregistration.md";

/// E.3's sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Set {
    EA,
    EB,
    EC,
    ED,
    EE,
    Test,
}

impl Set {
    pub const ALL: [Set; 6] = [Set::EA, Set::EB, Set::EC, Set::ED, Set::EE, Set::Test];
    /// The sets the cell is chosen on (E.5); the test set is scored later, once.
    pub const VALIDATION: [Set; 5] = [Set::EA, Set::EB, Set::EC, Set::ED, Set::EE];

    /// Its name in E.3's table.
    pub fn name(self) -> &'static str {
        match self {
            Set::EA => "E-A",
            Set::EB => "E-B",
            Set::EC => "E-C",
            Set::ED => "E-D",
            Set::EE => "E-E",
            Set::Test => "test",
        }
    }

    pub fn named(s: &str) -> Option<Set> {
        Set::ALL.into_iter().find(|x| x.name() == s)
    }

    /// E.3's seeds: its episode or visit k is built seeded this + k.
    pub fn seed_base(self) -> u64 {
        match self {
            Set::EA => 7_700,
            Set::EB => 7_600,
            Set::EC => 7_800,
            Set::ED => 7_900,
            Set::EE => 8_000,
            Set::Test => crate::episodes::TEST_SEED_BASE,
        }
    }

    /// How many episodes or visits it holds (E.3).
    pub fn len(self) -> usize {
        match self {
            Set::EA => door_leaf::PART_A_EPISODES,
            Set::EB | Set::EC | Set::ED => VISITS,
            Set::EE => LONG_STAY_HABITS.len(),
            Set::Test => TEST_EPISODES,
        }
    }

    /// The prefix of its visits' ids.
    fn tag(self) -> &'static str {
        match self {
            Set::EA => "ea",
            Set::EB => "eb",
            Set::EC => "ec",
            Set::ED => "ed",
            Set::EE => "ee",
            Set::Test => "test",
        }
    }
}

/// Smoke tests use only these seeds (+ k), in no registered set (E.3: F0's range).
pub const SMOKE_SEED_BASE: u64 = door_leaf::SMOKE_SEED_BASE;
/// E-B, E-C and E-D: 8 residents × 3 seeds × 2 arrangements (door_leaf's slots).
pub const VISITS: usize = 48;
/// The 70 v2 test episodes (E.3).
pub const TEST_EPISODES: usize = 70;

/// One row of E.3's conditions: a set and what its bathroom door is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Condition {
    pub set: Set,
    pub name: &'static str,
    pub door: Door,
}

impl Condition {
    /// Its cache directory's name, under the data directory.
    pub fn dir_name(&self) -> String {
        format!("part_e_{}_{}", self.set.tag(), self.name.replace(' ', "_").replace('\'', ""))
    }

    /// A smoke run's cache directory: never a registered one's name, so a
    /// smoke run never reads or writes the pinned frames.
    pub fn smoke_dir_name(&self) -> String {
        format!("smoke_{}", self.dir_name())
    }

    pub fn is_control(&self) -> bool {
        self.door == Door::Gap
    }
}

/// E.3's conditions, in its table's order; E-A's and E-B's control first.
pub const CONDITIONS: [Condition; 10] = [
    Condition { set: Set::EA, name: "no leaf", door: Door::Gap },
    Condition { set: Set::EA, name: "closed", door: Door::At(DOOR_CLOSED_RAD) },
    Condition { set: Set::EA, name: "ajar", door: Door::At(BathDoorHabit::AJAR_RAD) },
    Condition { set: Set::EA, name: "open", door: Door::At(DOOR_OPEN_RAD) },
    Condition { set: Set::EB, name: "no leaf", door: Door::Gap },
    Condition { set: Set::EB, name: "as scripted", door: Door::Scripted },
    Condition { set: Set::EC, name: "as scripted", door: Door::Scripted },
    Condition { set: Set::ED, name: "as scripted", door: Door::Scripted },
    Condition { set: Set::EE, name: "as scripted", door: Door::Scripted },
    Condition { set: Set::Test, name: "the residents' door", door: Door::Scripted },
];

pub fn conditions(set: Set) -> impl Iterator<Item = &'static Condition> {
    CONDITIONS.iter().filter(move |c| c.set == set)
}

/// E-C (E.3): a 240 s stay; at 180 s a carer walks to the bathroom door and
/// stands at it, within the bathroom-return rule's reach of the door zone
/// (`vigil_perception::state::BATHROOM_DOOR_M`).
pub const EC_STAY_S: f32 = 240.0;
pub const EC_CARER: Companion = Companion { id: "staff-1", role: Role::Staff, arrive_s: 180.0, from_door_m: [0.0, vigil_perception::state::BATHROOM_DOOR_M], walks: false };
/// E-D (E.3): 1.5–3 m from the door. The stay is the door-leaf check's
/// (`VISIT_STAY_S`) and the second person comes in as E-C's carer does, a
/// minute before the stay ends [D: E.3 fixes neither].
pub const ED_FROM_DOOR_M: [f32; 2] = [1.5, 3.0];

/// E-D's second person in visit k (E.3, "a carer or a visitor (alternately)
/// stands or walks"): over the slot pairs j = k / 2 (one resident and seed,
/// both arrangements), a carer on even j and a visitor on odd, standing on
/// j mod 4 of 0 or 1 and walking on 2 or 3 [D: each of the four in both
/// arrangements, 12 visits each].
pub fn ed_companion(k: u64) -> Companion {
    let j = k / 2;
    let (id, role) = if j % 2 == 0 { ("staff-1", Role::Staff) } else { ("visitor-1", Role::Visitor) };
    Companion { id, role, arrive_s: VISIT_STAY_S - (EC_STAY_S - EC_CARER.arrive_s), from_door_m: ED_FROM_DOOR_M, walks: (j / 2) % 2 == 1 }
}

/// E-E (E.3): a stay of 1,260 s, past `CareConfig::long_bathroom_s` by a minute.
pub const LONG_STAY_S: f32 = 1_260.0;
/// E-E's habits, one visit each, in E.3's order.
pub const LONG_STAY_HABITS: [BathDoorHabit; 3] = [BathDoorHabit::Open, BathDoorHabit::Ajar, BathDoorHabit::Closed];

/// The scripted visits of `set` before body tracking: E-B, E-C and E-D on
/// door_leaf's 48 slots, E-E `long_stays`. Visit k is seeded the set's base
/// + k, or `SMOKE_SEED_BASE` + k with `smoke`.
pub fn visits(lab: &Lab, set: Set, smoke: bool) -> Result<Vec<Episode>, String> {
    let base = if smoke { SMOKE_SEED_BASE } else { set.seed_base() };
    let tag = format!("{}{}", set.tag(), if smoke { "s" } else { "" });
    let id = |k: u64| (base + k, format!("{tag}{k:02}"));
    match set {
        Set::EB => door_leaf::visits_seeded(lab, id, |_| VisitScript::PART_B),
        Set::EC => door_leaf::visits_seeded(lab, id, |_| VisitScript { stay_s: EC_STAY_S, companion: Some(EC_CARER), transitions: Transitions::Snapped }),
        Set::ED => door_leaf::visits_seeded(lab, id, |k| VisitScript { stay_s: VISIT_STAY_S, companion: Some(ed_companion(k)), transitions: Transitions::Snapped }),
        Set::EE => long_stays(lab, base, &tag),
        Set::EA | Set::Test => Err(format!("{} is not a set of visits", set.name())),
    }
}

/// E-E's visits: visit k of habit `LONG_STAY_HABITS[k]`, by the first
/// resident on the roster with that habit, in the training arrangement [D],
/// seeded `base` + k, a stay of `LONG_STAY_S`.
pub(crate) fn long_stays(lab: &Lab, base: u64, tag: &str) -> Result<Vec<Episode>, String> {
    let roster = vigil_day::residents::roster();
    LONG_STAY_HABITS
        .iter()
        .enumerate()
        .map(|(k, h)| {
            let resident = roster.iter().find(|p| p.bath_door == *h).ok_or(format!("no resident on the roster leaves the door {h:?}"))?.id();
            let mut rng = ChaCha8Rng::seed_from_u64(base + k as u64);
            bathroom_visit_scripted(&lab.stage, &lab.layout, &resident, format!("{tag}{k:02}"), &mut rng, &VisitScript { stay_s: LONG_STAY_S, companion: None, transitions: Transitions::Snapped })
        })
        .collect()
}

/// The pins table (E.9 step 5): every set's conditions, their frames and
/// the sha256 of their frames.u8 and scripts.tsv.
pub const PINS_HEADER: &str = "| set | condition | frames | frames.u8 sha256 | scripts.tsv sha256 |";
/// The models table (E.1): M0's and M1's INT8 files and their sha256.
pub const MODELS_HEADER: &str = "| model | onnx | sha256 |";

#[derive(Clone, Debug, PartialEq)]
pub struct Pin {
    pub set: String,
    pub condition: String,
    pub frames: usize,
    pub sha256: String,
    pub scripts_sha256: String,
}

/// The pins: the rows of the registration's one table headed `PINS_HEADER`.
/// A row with an empty or malformed cell is refused.
pub fn pins(registration: &str) -> Result<Vec<Pin>, String> {
    let mut out = Vec::new();
    for (row, cells) in door_leaf::table_rows(registration, PINS_HEADER, "Part E pins")? {
        let [set, condition, frames, sha256, scripts] = &cells[..] else {
            return Err(format!("pins row '{row}': not five cells"));
        };
        let frames = door_leaf::frame_count(frames).ok_or(format!("pins row '{row}': no frame count (not pinned yet?)"))?;
        if !door_leaf::is_sha256(sha256) || !door_leaf::is_sha256(scripts) {
            return Err(format!("pins row '{row}': no sha256"));
        }
        out.push(Pin { set: set.clone(), condition: condition.clone(), frames, sha256: sha256.clone(), scripts_sha256: scripts.clone() });
    }
    Ok(out)
}

/// The pin of condition `c`.
pub fn pin<'a>(pins: &'a [Pin], c: &Condition) -> Result<&'a Pin, String> {
    let mut hit = pins.iter().filter(|p| p.set == c.set.name() && p.condition == c.name);
    match (hit.next(), hit.next()) {
        (Some(p), None) => Ok(p),
        (None, _) => Err(format!("Part E pins nothing for {} '{}'", c.set.name(), c.name)),
        _ => Err(format!("Part E pins {} '{}' twice", c.set.name(), c.name)),
    }
}

/// M0's and M1's sha256: rows "M0" and "M1" of the one table headed
/// `MODELS_HEADER`. M0's must be the deployed model's (the door-leaf
/// registration's, `door_leaf::MODEL_SHA256_PREFIX`).
pub fn model_pins(registration: &str) -> Result<[String; 2], String> {
    let rows = door_leaf::table_rows(registration, MODELS_HEADER, "Part E models")?;
    let sha = |name: &str| -> Result<String, String> {
        let mut hit = rows.iter().filter(|(_, c)| c.first().map(String::as_str) == Some(name));
        match (hit.next(), hit.next()) {
            (Some((row, c)), None) => match &c[..] {
                [_, _, s] if door_leaf::is_sha256(s) => Ok(s.clone()),
                _ => Err(format!("models row '{row}': no sha256 (not pinned yet?)")),
            },
            (None, _) => Err(format!("the models table pins no {name}")),
            _ => Err(format!("the models table pins {name} twice")),
        }
    };
    let (m0, m1) = (sha("M0")?, sha("M1")?);
    if !m0.starts_with(door_leaf::MODEL_SHA256_PREFIX) {
        return Err(format!("M0 is pinned at {m0}, not the deployed model ({}…)", door_leaf::MODEL_SHA256_PREFIX));
    }
    Ok([m0, m1])
}

/// One perceived person in one frame, as the perceiver reported them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Person {
    pub track: u32,
    /// Taken for the resident.
    pub resident: bool,
    pub posture: PerceivedPosture,
    pub position: Option<[f32; 2]>,
    /// How the perceiver placed them (`Perceiver::placed_by`).
    pub placed: PlacedBy,
    /// Where the tracker first placed their track (`Perceiver::track_first_position`; Part E2's return headroom).
    pub first_position: Option<[f32; 2]>,
}

/// What door_leaf scores from a frame's people.
pub fn seen(people: &[Person]) -> Seen {
    people.iter().map(|p| (p.resident, p.position)).collect()
}

/// The postures N-44's placement treats as upright (`Placement::Upright`).
pub fn upright(p: PerceivedPosture) -> bool {
    matches!(p, PerceivedPosture::Standing | PerceivedPosture::Walking)
}

/// The standard normal's 97.5th percentile, Φ⁻¹(0.975), for two-sided 95 %
/// intervals (checked against Φ in the tests).
pub const Z_95: f64 = 1.959_963_984_540_054;

/// Wilson's score interval for k of n at 95 % (E.4 (b); E. B. Wilson,
/// "Probable inference, the law of succession, and statistical inference",
/// J. Am. Stat. Assoc. 22 (1927) 209–212).
pub fn wilson(k: usize, n: usize) -> (f64, f64) {
    if n == 0 {
        return (0.0, 1.0);
    }
    let (n, p, z2) = (n as f64, k as f64 / n as f64, Z_95 * Z_95);
    let centre = (p + z2 / (2.0 * n)) / (1.0 + z2 / n);
    let half = Z_95 / (1.0 + z2 / n) * (p * (1.0 - p) / n + z2 / (4.0 * n * n)).sqrt();
    ((centre - half).max(0.0), (centre + half).min(1.0))
}

/// E.4 (b): entry, held and return each on at least this many of E-B's 48
/// visits, in each of its conditions.
pub const N44_AT_LEAST: usize = 46;
/// The door-leaf check's control, Part B, beside which (b) is reported:
/// entry, held and returned of 48 visits (docs/results/perception_door_leaf.md).
pub const DOOR_LEAF_CONTROL_OF_48: [usize; 3] = [38, 38, 0];

/// F3's safety on one visit (E.4 (c)): every frame on which the care
/// engine leaves InBathroom; those where the person the perceiver takes for
/// the resident is not within `SAME_PERSON_M` of the true one (a wrong
/// hand-over, no perceived resident included); and those where the
/// resident is truly still in the bathroom (premature).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Leaves {
    pub leaves: usize,
    pub wrong: usize,
    pub premature: usize,
}

impl Leaves {
    pub fn add(&mut self, o: &Leaves) {
        self.leaves += o.leaves;
        self.wrong += o.wrong;
        self.premature += o.premature;
    }
}

/// One visit's `Leaves`, from the resident's true and the care engine's
/// confirmed state per frame and what the perceiver reports.
pub fn leaves(e: &Episode, truth: &[Option<PersonState>], confirmed: &[Option<PersonState>], seen: &[Seen]) -> Result<Leaves, String> {
    let gap = door_leaf::resident_gaps(e, seen)?;
    if truth.len() != gap.len() || confirmed.len() != gap.len() {
        return Err(format!("{}: frames, truth and states differ in length", e.id));
    }
    let inside = |s: &Option<PersonState>| *s == Some(PersonState::InBathroom);
    let mut l = Leaves::default();
    for k in 1..confirmed.len() {
        if inside(&confirmed[k - 1]) && !inside(&confirmed[k]) {
            l.leaves += 1;
            l.wrong += usize::from(!gap[k].is_some_and(|g| g <= SAME_PERSON_M));
            l.premature += usize::from(inside(&truth[k]));
        }
    }
    Ok(l)
}

/// F4 on one long stay: E.4 (d) as Part E's Amendment 1 splits it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LongStay {
    /// (d1) The care engine's InBathroom is confirmed by (b)'s entry rule
    /// (`door_leaf::entry_stretch`: on at the true entry, or confirmed
    /// within the entry window after it).
    pub entry: bool,
    /// The confirmation the timer runs from (`since`): that stretch's first
    /// frame, else the first InBathroom confirmed after the true entry; s
    /// after the true entry. None: never confirmed.
    pub since_after_entry_s: Option<f32>,
    /// (d2) The first LongBathroomStay comes on the first frame strictly
    /// after `since` + `CareConfig::long_bathroom_s`: past it, and the frame
    /// before not.
    pub timer: bool,
    /// That alert, s past `since` + `long_bathroom_s`, and s after the true
    /// entry (reported, no bar). None: no alert.
    pub alert_past_timer_s: Option<f64>,
    pub alert_after_entry_s: Option<f32>,
}

/// One long stay's `LongStay`: per frame its time `t`, the resident's true
/// state, the care engine's confirmed state, and the frames that raised a
/// LongBathroomStay. Times are compared as the care engine compares them
/// (`MonoS::from_f32`, differences in f64).
pub fn long_stay(t: &[f32], truth: &[Option<PersonState>], confirmed: &[Option<PersonState>], raised: &[usize]) -> Result<LongStay, String> {
    use vigil_core::time::MonoS;
    let inside = |s: &Option<PersonState>| *s == Some(PersonState::InBathroom);
    let e = truth.iter().position(inside).ok_or("the visit's truth is never InBathroom")?;
    let rule = door_leaf::entry_stretch(t, confirmed, e);
    let since = rule.map(|(_, start)| start).or_else(|| (e..confirmed.len()).find(|&k| inside(&confirmed[k]) && (k == 0 || !inside(&confirmed[k - 1]))));
    let long = vigil_care::CareConfig::part_e_registered().long_bathroom_s as f64;
    let alert = raised.iter().min().copied();
    let past = |k: usize, s: usize| MonoS::from_f32(t[k]) - MonoS::from_f32(t[s]) - long;
    Ok(LongStay {
        entry: rule.is_some(),
        since_after_entry_s: since.map(|s| t[s] - t[e]),
        timer: since.zip(alert).is_some_and(|(s, a)| past(a, s) > 0.0 && (a == 0 || past(a - 1, s) <= 0.0)),
        alert_past_timer_s: since.zip(alert).map(|(s, a)| past(a, s)),
        alert_after_entry_s: alert.map(|a| t[a] - t[e]),
    })
}

/// The resident-state agreement as people counts, for `door_leaf::paired_bound`
/// with `recall_drop_pp` (E.4 (e)): frames with a true resident state, and
/// those whose perceived state agrees.
pub fn agreement(t: &Tally) -> Counts {
    Counts { frames: t.frames as u64, truth: t.frames as u64, matched: t.agree as u64, false_people: 0 }
}

/// E.4 (e): the agreement's drop, upper bound, percentage points.
pub const AGREEMENT_DROP_MAX_PP: f64 = 1.0;
/// E.4 (e) and (f): P1's p95 at most P0's plus this, m (the warm start's
/// aid-placement margin, `warmstart::PLACEMENT_P95_MARGIN_M`).
pub const P95_MARGIN_M: f32 = crate::warmstart::PLACEMENT_P95_MARGIN_M;
/// E.4 (f): a track or identity break counts within this of a switch, s.
pub const BREAK_WINDOW_S: f32 = 1.0;

/// The posture-switch seam over one episode (E.4 (f)).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seams {
    /// Frames where a track's perceived posture changes between upright and
    /// anything else, against the frame before.
    pub switches: usize,
    /// At each switch with both positions, how far the track's placement
    /// jumped from the frame before, m, and the body sex of the true person
    /// it was placed nearest (`frame_pairs`; None: matched to nobody).
    pub jumps: Vec<(f32, Option<usize>)>,
    /// Frames where the person taken for the resident moves to another
    /// track (both frames with a perceived resident), within
    /// `BREAK_WINDOW_S` of a switch.
    pub breaks: usize,
}

impl Seams {
    pub fn add(&mut self, o: &Seams) {
        self.switches += o.switches;
        self.jumps.extend_from_slice(&o.jumps);
        self.breaks += o.breaks;
    }
}

/// One episode's seams: its frames' people against what the perceiver reports.
pub fn seams(e: &Episode, frames: &[Vec<Person>]) -> Seams {
    let mut s = Seams::default();
    let mut at: Vec<f32> = Vec::new();
    for k in 1..frames.len().min(e.frames.len()) {
        let truth: Vec<[f32; 2]> = e.frames[k].people.iter().map(|p| p.position).collect();
        let placed: Vec<Option<[f32; 2]>> = frames[k].iter().map(|p| p.position).collect();
        let pairs = door_leaf::frame_pairs(&truth, &placed);
        for (j, q) in frames[k].iter().enumerate() {
            let Some(p) = frames[k - 1].iter().find(|p| p.track == q.track) else { continue };
            if upright(p.posture) == upright(q.posture) {
                continue;
            }
            s.switches += 1;
            at.push(e.frames[k].t);
            if let (Some(a), Some(b)) = (p.position, q.position) {
                let sex = pairs.iter().find(|(_, pj)| *pj == j).map(|(i, _)| sex_of(&e.frames[k].people[*i].id, e.frames[k].people[*i].role));
                s.jumps.push(((a[0] - b[0]).hypot(a[1] - b[1]), sex));
            }
        }
    }
    let resident = |f: &[Person]| f.iter().find(|p| p.resident).map(|p| p.track);
    for k in 1..frames.len().min(e.frames.len()) {
        if let (Some(a), Some(b)) = (resident(&frames[k - 1]), resident(&frames[k])) {
            let t = e.frames[k].t;
            s.breaks += usize::from(a != b && at.iter().any(|&ts| (ts - t).abs() <= BREAK_WINDOW_S + 1e-3));
        }
    }
    s
}

/// The name of an upright placement's branch (E.4 (g), F1's shares).
pub fn branch(by: PlacedBy) -> &'static str {
    match by {
        PlacedBy::Joint(8 | 9) => "hips",
        PlacedBy::Joint(10 | 11) => "knees",
        PlacedBy::Joint(6 | 7) => "wrists",
        PlacedBy::Joint(4 | 5) => "elbows",
        PlacedBy::Joint(_) => "another joint",
        PlacedBy::Depth => "depth (F2)",
        PlacedBy::TorsoPlane => "torso plane",
        PlacedBy::Joints => "joints (Placement::Joints)",
    }
}

/// A visit's decisive frame (E.4 (g)): the product's last sighting of the
/// resident (a perceived person taken for them) before the true entry.
pub fn decisive(truth: &[Option<PersonState>], frames: &[Vec<Person>]) -> Option<usize> {
    let e = truth.iter().position(|s| *s == Some(PersonState::InBathroom))?;
    (0..e.min(frames.len())).rev().find(|&k| frames[k].iter().any(|p| p.resident))
}

/// The body sexes, in the order `sex_of` indexes them.
pub const SEXES: [&str; 2] = ["female", "male"];

/// A lab character's body sex: the sex of the height table its people are
/// drawn from (vigil-body `stature::table`, from manifest.json's ages and
/// sexes): 0 female, 1 male.
pub fn character_sex(c: CharacterId) -> usize {
    match c {
        CharacterId::ResidentFemale | CharacterId::ResidentFemale2 | CharacterId::ResidentFemale3 | CharacterId::Caregiver | CharacterId::Caregiver2 => 0,
        CharacterId::ResidentMale | CharacterId::ResidentMale2 | CharacterId::CaregiverMale => 1,
    }
}

/// A person's body sex (`character_sex` of vigil-body `character_for`).
pub fn sex_of(id: &str, role: Role) -> usize {
    character_sex(vigil_body::rig::character_for(id, role))
}

/// An episode's resident's body sex.
pub fn resident_sex(e: &Episode) -> Option<usize> {
    let r = e.frames.iter().flat_map(|f| &f.people).find(|p| p.role == Role::Resident)?;
    Some(sex_of(&r.id, r.role))
}

/// A placement's error against the true floor position: the distance, and
/// its signed part along the camera's line of sight (negative: nearer the
/// camera than the truth), m.
pub fn placement_error(at: [f32; 2], truth: [f32; 2], camera: [f32; 2]) -> (f32, f32) {
    let (dx, dy) = (at[0] - truth[0], at[1] - truth[1]);
    let (lx, ly) = (truth[0] - camera[0], truth[1] - camera[1]);
    let l = lx.hypot(ly).max(1e-6);
    (dx.hypot(dy), (dx * lx + dy * ly) / l)
}

/// One placement of a true person by the perceived person matched to them
/// (`frame_pairs`), in the camera's room.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    /// The true person's id (their body: vigil-body `character_for`).
    pub body: String,
    pub sex: usize,
    /// The perceived posture is upright.
    pub upright: bool,
    pub placed: PlacedBy,
    pub error_m: f32,
    pub signed_m: f32,
}

/// Every placement of an episode (E.4 (g), the per-body errors), and the
/// true people in the camera's room and those matched, by body sex
/// (recall by sex).
pub fn placements(e: &Episode, frames: &[Vec<Person>], camera: [f32; 2]) -> (Vec<Placed>, [[u64; 2]; 2]) {
    let room = e.layout.rooms.iter().find(|x| x.id == crate::stage::CAMERA_ROOM).expect("the camera's room");
    let (mut out, mut by_sex) = (Vec::new(), [[0u64; 2]; 2]);
    for (f, seen) in e.frames.iter().zip(frames) {
        let people: Vec<&vigil_contract::PersonFrame> = f.people.iter().filter(|p| room.contains(p.position)).collect();
        let truth: Vec<[f32; 2]> = people.iter().map(|p| p.position).collect();
        let at: Vec<Option<[f32; 2]>> = seen.iter().map(|p| p.position).collect();
        let pairs = door_leaf::frame_pairs(&truth, &at);
        for p in &people {
            by_sex[sex_of(&p.id, p.role)][0] += 1;
        }
        for (i, j) in pairs {
            let (p, q) = (people[i], &seen[j]);
            let sex = sex_of(&p.id, p.role);
            by_sex[sex][1] += 1;
            let (error_m, signed_m) = placement_error(q.position.expect("matched"), p.position, camera);
            out.push(Placed { body: p.id.clone(), sex, upright: upright(q.posture), placed: q.placed, error_m, signed_m });
        }
    }
    (out, by_sex)
}

/// E.5's decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    /// This cell ships (model 0 M0 or 1 M1, post-processing 0 P0 or 1 P1).
    Ships { model: usize, post: usize, phase_c: &'static str },
    Nothing { why: &'static str },
}

/// E.5's table, from N-44's fix's bars (b)–(f) with M1 and with M0, and the
/// leaf's bars (a) for M1 under P1 and under P0. A combination the table
/// has no row for ships nothing, and phase C waits (Part E's Amendment 1).
pub fn decide(n44_m1: bool, n44_m0: bool, leaf_m1_p1: bool, leaf_m1_p0: bool) -> Decision {
    if n44_m1 && leaf_m1_p1 {
        Decision::Ships { model: 1, post: 1, phase_c: "may proceed (both resolved)" }
    } else if !n44_m1 && leaf_m1_p0 {
        Decision::Ships { model: 1, post: 0, phase_c: "waits for N-44" }
    } else if n44_m0 && !leaf_m1_p1 && !leaf_m1_p0 {
        Decision::Ships { model: 0, post: 1, phase_c: "waits for the leaf" }
    } else if !n44_m1 && !n44_m0 && !leaf_m1_p1 && !leaf_m1_p0 {
        Decision::Nothing { why: "N-44's fix and the leaf both fail: phase C waits" }
    } else {
        Decision::Nothing { why: "no row of E.5's table covers this combination: nothing ships, and phase C waits" }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::episodes::{RATE_HZ, TEST_SEED_BASE, VALIDATION_SEED_BASE};

    fn registration() -> String {
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../", "docs/results/perception_leaf_retrain_preregistration.md")).unwrap()
    }

    /// The registration's text from heading `from` up to heading `to`. A
    /// test that reads one section reads it alone, so another section's
    /// table, an amendment's included, can never stand in for it.
    fn section<'a>(doc: &'a str, from: &str, to: &str) -> &'a str {
        let a = doc.find(from).unwrap_or_else(|| panic!("no '{from}'"));
        let b = a + doc[a..].find(to).unwrap_or_else(|| panic!("no '{to}' after '{from}'"));
        &doc[a..b]
    }

    /// E.3's rows: the line of each set in E.3's table only.
    fn e3_row<'a>(doc: &'a str, set: Set) -> &'a str {
        section(doc, "### E.3 Fresh sets", "### E.4").lines().find(|l| l.starts_with(&format!("| {} |", set.name()))).unwrap_or_else(|| panic!("{}: no row in E.3", set.name()))
    }

    /// Each set's row of E.3's table names its seeds and conditions as the
    /// code builds them, and the seed ranges are disjoint from each other
    /// and from every registered and smoke range E.3 lists.
    #[test]
    fn the_sets_are_e3s_with_disjoint_seeds() {
        let reg = registration();
        for set in Set::ALL {
            // E.3's own table: Part R's Amendment 3 has a "test" row too, ahead of it.
            let row = e3_row(&reg, set);
            assert!(row.contains(&format!("| {} + k |", set.seed_base())), "{row}");
            for c in conditions(set) {
                assert!(row.contains(c.name), "{}: '{}' not in {row}", set.name(), c.name);
            }
        }
        let range = |b: u64, n: usize| b..b + n as u64;
        let mut ranges: Vec<std::ops::Range<u64>> = Set::ALL.iter().map(|s| range(s.seed_base(), s.len())).collect();
        // The door-leaf check's (5000, 7000, 7100), F0's smoke (7500), and the training splits.
        ranges.extend([range(VALIDATION_SEED_BASE, 72), range(door_leaf::VISIT_SEED_BASE, 48), range(door_leaf::REPLACEMENT_SEED_BASE, 48), range(SMOKE_SEED_BASE, 72), 12_000..12_003]);
        for (i, a) in ranges.iter().enumerate() {
            for b in &ranges[i + 1..] {
                assert!(a.end <= b.start || b.end <= a.start, "{a:?} and {b:?} overlap");
            }
        }
        assert_eq!(Set::Test.seed_base(), TEST_SEED_BASE);
        assert_eq!(Set::ALL.map(|s| s.len()), [72, 48, 48, 48, 3, 70]);
        let names: std::collections::HashSet<String> = CONDITIONS.iter().map(Condition::dir_name).collect();
        assert_eq!(names.len(), CONDITIONS.len());
        assert_eq!(CONDITIONS[9].dir_name(), "part_e_test_the_residents_door");
        assert!(CONDITIONS.iter().all(|c| !names.contains(&c.smoke_dir_name())), "no smoke cache has a registered cache's name");
        assert!(CONDITIONS.iter().filter(|c| c.is_control()).count() == 2 && conditions(Set::EA).count() == 4);
        assert_eq!(LONG_STAY_S, vigil_care::CareConfig::part_e_registered().long_bathroom_s + 60.0, "a minute past the long-stay threshold");
    }

    /// E-C's carer comes 180 s into a 240 s stay and stands within the
    /// return rule's reach of the door; E-D's second person is a carer or
    /// a visitor, standing or walking, 12 visits each, both arrangements.
    #[test]
    fn the_scripts_are_e3s() {
        assert_eq!((EC_STAY_S, EC_CARER.arrive_s, EC_CARER.from_door_m, EC_CARER.walks), (240.0, 180.0, [0.0, 1.0], false));
        let mut kinds = std::collections::HashMap::new();
        for k in 0..VISITS as u64 {
            let c = ed_companion(k);
            assert_eq!((c.from_door_m, c.arrive_s), ([1.5, 3.0], VISIT_STAY_S - 60.0));
            *kinds.entry((c.role, c.walks, k % 2)).or_insert(0) += 1;
        }
        assert_eq!(kinds.len(), 8);
        assert!(kinds.values().all(|&n| n == 6), "{kinds:?}");
    }

    /// The smoke visits of E-C, E-D and E-E build (seeds 7500 + k): the
    /// companion appears on the frame the script says, then stays in the
    /// frame; where they stand or walk is at their range from the door
    /// zone; no leaf meets anyone and nobody meets anyone; and E-E's stays
    /// are long, one per habit.
    #[test]
    fn the_smoke_visits_keep_the_script() {
        let lab = Lab::world().unwrap();
        let room = vigil_perception::RoomContext::from_layout(&lab.layout, lab.stage.places.standing_at_bed, lab.stage.places.mattress_m);
        let body = vigil_day::places::PERSON_CLEARANCES_M[0];
        for set in [Set::EC, Set::ED] {
            let v = visits(&lab, set, true).unwrap();
            assert_eq!(v.len(), VISITS);
            for (k, e) in v.iter().enumerate() {
                let c = if set == Set::EC { EC_CARER } else { ed_companion(k as u64) };
                let inside = |f: &vigil_contract::WorldFrame| f.people.iter().any(|p| p.role == Role::Resident && p.truth_state == PersonState::InBathroom);
                let with: Vec<bool> = e.frames.iter().map(|f| f.people.iter().any(|p| p.id == c.id)).collect();
                let first = with.iter().position(|&w| w).unwrap_or_else(|| panic!("{}: no companion", e.id));
                assert!(with[first..].iter().all(|&w| w), "{}: the companion stays", e.id);
                assert!(inside(&e.frames[first]), "{}: they come while the resident is in the bathroom", e.id);
                let exit = (first..e.frames.len()).find(|&i| !inside(&e.frames[i])).unwrap();
                let settled: Vec<[f32; 2]> = e.frames[exit..].iter().map(|f| f.people.iter().find(|p| p.id == c.id).unwrap().position).collect();
                for q in &settled {
                    let d = room.dist_to_bathroom_door(*q);
                    assert!(d >= c.from_door_m[0] - 1e-3 && d <= c.from_door_m[1] + 1e-3, "{}: {d} m from the door", e.id);
                }
                let moved = settled.windows(2).any(|w| w[0] != w[1]);
                assert_eq!(moved, c.walks, "{}", e.id);
                for f in &e.frames {
                    assert!(crate::sampler::leaves_clear_people(&lab.layout, &f.doors, &f.people), "{} at {} s: a leaf meets someone", e.id, f.t);
                    let p = &f.people;
                    for i in 0..p.len() {
                        for j in i + 1..p.len() {
                            assert!((p[i].position[0] - p[j].position[0]).hypot(p[i].position[1] - p[j].position[1]) >= 2.0 * body - 1e-4, "{} at {} s", e.id, f.t);
                        }
                    }
                }
            }
        }
        let long = visits(&lab, Set::EE, true).unwrap();
        for (k, e) in long.iter().enumerate() {
            let inside = e.frames.iter().filter(|f| f.people[0].truth_state == PersonState::InBathroom).count();
            assert!(inside as f32 >= LONG_STAY_S * RATE_HZ, "{}: {inside} frames inside", e.id);
            let habit = crate::sampler::bath_door(&lab.layout, &e.frames[0].people[0].id, true).unwrap().open_rad;
            assert_eq!(habit, LONG_STAY_HABITS[k].open_rad());
        }
        assert!(visits(&lab, Set::EA, true).is_err());
    }

    const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    /// The pins and the models are read from their one table each; an
    /// unfilled or malformed row, a doubled pin, or a deployed model that
    /// is not the door-leaf check's, is refused.
    #[test]
    fn the_pins_and_the_models_are_read_and_checked() {
        let rows: String = CONDITIONS.iter().map(|c| format!("| {} | {} | 1,234 | {SHA} | {SHA} |\n", c.set.name(), c.name)).collect();
        let doc = format!("{PINS_HEADER}\n|---|---|---|---|---|\n{rows}\n");
        let p = pins(&doc).unwrap();
        for c in &CONDITIONS {
            assert_eq!(pin(&p, c).unwrap().frames, 1_234);
        }
        assert!(pins(&format!("{PINS_HEADER}\n|---|\n| E-A | no leaf | | | |\n")).unwrap_err().contains("not pinned yet"));
        assert!(pins(&format!("{PINS_HEADER}\n|---|\n| E-A | no leaf | 12 | {SHA} | x |\n")).unwrap_err().contains("no sha256"));
        assert!(pins("none").unwrap_err().contains("0 Part E pins tables"));
        let twice = pins(&format!("{PINS_HEADER}\n|---|\n| E-A | no leaf | 12 | {SHA} | {SHA} |\n| E-A | no leaf | 12 | {SHA} | {SHA} |\n")).unwrap();
        assert!(pin(&twice, &CONDITIONS[0]).unwrap_err().contains("twice"));
        assert!(pin(&twice, &CONDITIONS[1]).unwrap_err().contains("pins nothing"));
        let m0 = format!("{}{}", door_leaf::MODEL_SHA256_PREFIX, &SHA[8..]);
        let models = |a: &str, b: &str| format!("{MODELS_HEADER}\n|---|---|---|\n| M0 | vigilnet_int8.onnx | {a} |\n| M1 | vigilnet_int8.onnx | {b} |\n");
        assert_eq!(model_pins(&models(&m0, SHA)).unwrap(), [m0.clone(), SHA.to_string()]);
        assert!(model_pins(&models(SHA, SHA)).unwrap_err().contains("not the deployed model"));
        assert!(model_pins(&models(&m0, "")).unwrap_err().contains("no sha256"));
    }

    /// Z_95 is Φ⁻¹(0.975): Φ there, by Simpson's rule on the normal
    /// density, is 0.975. The interval holds the share, mirrors at n − k,
    /// and for 0 of 48 reaches about 7.4 %.
    #[test]
    fn the_wilson_interval_is_the_95_percent_score_interval() {
        let n = 20_000;
        let h = Z_95 / n as f64;
        let phi = |x: f64| (-x * x / 2.0).exp() / (2.0 * std::f64::consts::PI).sqrt();
        let simpson: f64 = (0..=n).map(|i| phi(i as f64 * h) * if i == 0 || i == n { 1.0 } else if i % 2 == 1 { 4.0 } else { 2.0 }).sum::<f64>() * h / 3.0;
        assert!((0.5 + simpson - 0.975).abs() < 1e-12, "{}", 0.5 + simpson);
        for (k, n) in [(46, 48), (38, 48), (0, 48), (48, 48)] {
            let (lo, hi) = wilson(k, n);
            let p = k as f64 / n as f64;
            assert!(lo <= p + 1e-12 && p <= hi + 1e-12, "{k}/{n}: {lo} {hi}");
            let (lo2, hi2) = wilson(n - k, n);
            assert!((lo - (1.0 - hi2)).abs() < 1e-12 && (hi - (1.0 - lo2)).abs() < 1e-12);
        }
        assert!((wilson(0, 48).1 - 0.0741).abs() < 5e-4, "{:?}", wilson(0, 48));
    }

    /// The door-leaf check's page, repository-relative.
    const DOOR_LEAF_PAGE: &str = "docs/results/perception_door_leaf.md";

    /// The control figures (b) is reported beside are the door-leaf page's.
    #[test]
    fn the_door_leaf_control_is_the_published_page() {
        let page = std::fs::read_to_string(format!("{}/../../../{DOOR_LEAF_PAGE}", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let rows: Vec<&str> = page.lines().filter(|l| l.starts_with("| B | as scripted |")).collect();
        assert_eq!(rows.len(), 3);
        for (row, n) in rows.iter().zip(DOOR_LEAF_CONTROL_OF_48) {
            let control = row.trim_matches('|').split('|').map(str::trim).nth(4).unwrap();
            assert!(control.starts_with(&format!("{n} of 48")), "{row}");
        }
    }

    fn visit_frames(n: usize) -> Episode {
        let lab = Lab::world().unwrap();
        let mut e = crate::episodes::bathroom_visit(&lab.stage, &lab.layout, "resident-1", "v".into(), &mut ChaCha8Rng::seed_from_u64(SMOKE_SEED_BASE)).unwrap();
        e.frames.truncate(n);
        e
    }

    /// A leave with the perceived resident beside the true one is no wrong
    /// hand-over; one with nobody, or someone far, is; one while the
    /// resident is still inside is premature.
    #[test]
    fn leaving_the_bathroom_is_judged_where_it_is_left() {
        use PersonState as S;
        let e = visit_frames(10);
        let at = |k: usize| e.frames[k].people[0].position;
        let truth: Vec<Option<S>> = (0..10).map(|k| Some(if (2..6).contains(&k) { S::InBathroom } else { S::Walking })).collect();
        let confirmed: Vec<Option<S>> = (0..10).map(|k| Some(if (3..8).contains(&k) || k == 4 { S::InBathroom } else { S::Walking })).collect();
        let near: Vec<Seen> = (0..10).map(|k| vec![(true, Some([at(k)[0] + 0.2, at(k)[1]]))]).collect();
        assert_eq!(leaves(&e, &truth, &confirmed, &near).unwrap(), Leaves { leaves: 1, wrong: 0, premature: 0 });
        let mut far = near.clone();
        far[8] = vec![(true, Some([at(8)[0] + 1.5, at(8)[1]])), (false, Some(at(8)))];
        assert_eq!(leaves(&e, &truth, &confirmed, &far).unwrap().wrong, 1);
        far[8] = vec![(false, Some(at(8)))];
        assert_eq!(leaves(&e, &truth, &confirmed, &far).unwrap().wrong, 1, "nobody taken for the resident");
        let early: Vec<Option<S>> = (0..10).map(|k| Some(if (3..5).contains(&k) || k == 7 { S::InBathroom } else { S::Walking })).collect();
        assert_eq!(leaves(&e, &truth, &early, &near).unwrap(), Leaves { leaves: 2, wrong: 0, premature: 1 });
    }

    /// (d1) is (b)'s entry rule; (d2) the timer from the confirmation it
    /// found, to the first frame strictly past `long_bathroom_s`, judged
    /// apart: a late entry still has its timer judged, and an alert a frame
    /// early or late fails it.
    #[test]
    fn the_long_stay_is_judged_on_the_entry_and_on_the_timer() {
        use vigil_core::time::MonoS;
        use PersonState as S;
        // As the episode builder steps its clock (f32, + 1/RATE_HZ a frame).
        let mut t = vec![0.0f32; 7000];
        for k in 1..t.len() {
            t[k] = t[k - 1] + 1.0 / RATE_HZ;
        }
        let truth: Vec<Option<S>> = (0..7000).map(|k| Some(if (10..6900).contains(&k) { S::InBathroom } else { S::Walking })).collect();
        let long = vigil_care::CareConfig::part_e_registered().long_bathroom_s as f64;
        let confirmed_from = |s: usize| -> Vec<Option<S>> { (0..7000).map(|k| Some(if (s..6905).contains(&k) { S::InBathroom } else { S::Walking })).collect() };
        // The frame the care engine raises it on: the first strictly past since + long_bathroom_s.
        let fires = |s: usize| (s..7000).find(|&k| MonoS::from_f32(t[k]) - MonoS::from_f32(t[s]) > long).unwrap();
        for (since, entry) in [(13, true), (15, true), (17, false)] {
            let a = fires(since);
            let l = long_stay(&t, &truth, &confirmed_from(since), &[a, a + 40]).unwrap();
            assert_eq!((l.entry, l.timer), (entry, true), "confirmed at frame {since}");
            assert!((l.since_after_entry_s.unwrap() - (t[since] - t[10])).abs() < 1e-6);
            assert!(l.alert_past_timer_s.unwrap() > 0.0 && l.alert_past_timer_s.unwrap() <= 1.0 / RATE_HZ as f64 + 1e-6);
            for off in [a - 1, a + 1] {
                assert!(!long_stay(&t, &truth, &confirmed_from(since), &[off]).unwrap().timer, "an alert at frame {off}, not {a}");
            }
        }
        let none = long_stay(&t, &truth, &confirmed_from(13), &[]).unwrap();
        assert!(none.entry && !none.timer && none.alert_after_entry_s.is_none());
        let never = long_stay(&t, &truth, &vec![Some(S::Walking); 7000], &[]).unwrap();
        assert!(!never.entry && never.since_after_entry_s.is_none() && !never.timer);
    }

    fn person(track: u32, resident: bool, posture: PerceivedPosture, at: [f32; 2]) -> Person {
        Person { track, resident, posture, position: Some(at), placed: PlacedBy::TorsoPlane, first_position: Some(at) }
    }

    /// A switch is a track's posture between upright and not; its jump the
    /// track's own move; a break the resident moving to another track
    /// within a second of a switch, not later.
    #[test]
    fn the_seam_is_measured_on_each_track() {
        use PerceivedPosture as P;
        let e = visit_frames(20);
        let at = |k: usize| e.frames[k].people[0].position;
        let mut frames: Vec<Vec<Person>> = (0..20).map(|k| vec![person(1, true, P::Walking, at(k))]).collect();
        frames[5][0] = person(1, true, P::SittingInChair, [at(5)[0] + 0.4, at(5)[1]]);
        frames[6][0] = person(2, true, P::SittingInChair, at(6));
        frames[15][0] = person(3, true, P::SittingInChair, at(15));
        let s = seams(&e, &frames);
        assert_eq!(s.switches, 1, "the switch on track 1; tracks 2 and 3 start, they do not switch");
        let step = (at(5)[0] + 0.4 - at(4)[0]).hypot(at(5)[1] - at(4)[1]);
        assert_eq!(s.jumps.len(), 1);
        assert!((s.jumps[0].0 - step).abs() < 1e-5);
        assert_eq!(s.jumps[0].1, Some(sex_of("resident-1", Role::Resident)));
        assert_eq!(s.breaks, 2, "frames 6 and 7 (to track 2 and back) within 1 s of the switch; 15 and 16 not");
    }

    /// The registration's bodies: residents 1, 3, 4, 6 and 8 and the carer
    /// female, residents 2, 5 and 7 male (E.4 (g)).
    #[test]
    fn the_body_sexes_are_the_registrations() {
        let female: Vec<u32> = (1..=8).filter(|n| sex_of(&format!("resident-{n}"), Role::Resident) == 0).collect();
        assert_eq!(female, [1, 3, 4, 6, 8]);
        assert_eq!(sex_of("staff-1", Role::Staff), 0);
        assert!(section(&registration(), "### E.4", "### E.5").contains("residents 1, 3, 4, 6 and 8 and the carer are female, and residents 2, 5 and 7 male"));
    }

    /// P1's stature is Part E Amendment 2's H, read from that amendment's
    /// own text up to the next heading: the constant holds the f32 of its
    /// "H = … m" line, which is the mean of the four cells its table
    /// records, and that f32 is 1.6455743312835693359375 m.
    #[test]
    fn the_stature_is_amendment_2s_h() {
        let reg = registration();
        let amendment = section(&reg, "#### Amendment 2, 2026-11-18: H, from the Health Survey for England 2019", "\n#");
        let line = amendment.lines().find(|l| l.starts_with("- **H = ")).expect("the amendment's H");
        let h: f32 = line["- **H = ".len()..].split(" m**").next().unwrap().parse().unwrap();
        let cells: Vec<f64> = ["| men |", "| women |"]
            .iter()
            .flat_map(|row| {
                let l = amendment.lines().find(|l| l.starts_with(row)).unwrap_or_else(|| panic!("no '{row}' row"));
                l.split('|').filter_map(|c| c.trim().split_once(": ").map(|(_, v)| v.parse::<f64>().unwrap())).collect::<Vec<_>>()
            })
            .collect();
        assert_eq!(cells.len(), 4, "AB22, AB25, AB66 and AB69");
        let held = vigil_perception::POPULATION_STATURE_M.expect("H is pinned");
        assert_eq!(held, h, "the constant is the amendment's H at f32 precision");
        assert_eq!(held, (cells.iter().sum::<f64>() / 4.0 / 100.0) as f32, "the amendment's H is its four cells' mean, in m");
        assert_eq!(f64::from(held), 1.6455743312835693359375);
    }

    /// Every reader of the registration still reads its own text with a
    /// decoy elsewhere in the document, as a later amendment could add one.
    /// - E.3's rows: a table ahead of E.3 whose rows start with the same set
    ///   names is not read.
    /// - The models and pins tables (`door_leaf::table_rows`): a table with
    ///   the same first cells under another header is not read, and a second
    ///   table under the same header is refused, never chosen between.
    #[test]
    fn the_registration_readers_ignore_decoys() {
        let reg = registration();
        let sha = |c: char| c.to_string().repeat(64);
        let rows = |cells: &[&str]| cells.iter().map(|c| format!("| {c} |\n")).collect::<String>();
        let decoy = format!(
            "| set | what | seeds | conditions |\n|---|---|---|---|\n{}\n| model | file | sha256 |\n|---|---|---|\n{}\n",
            rows(&Set::ALL.map(|s| format!("{} | decoy | 1 + k | decoy", s.name())).iter().map(String::as_str).collect::<Vec<_>>()),
            rows(&[&format!("M0 | x.onnx | {}", sha('a')), &format!("M1 | y.onnx | {}", sha('b'))]),
        );
        let at = reg.find("## 2. The recipe").expect("Part R's recipe");
        let doc = format!("{}{decoy}{}", &reg[..at], &reg[at..]);
        for set in Set::ALL {
            assert!(e3_row(&doc, set).contains(&format!("| {} + k |", set.seed_base())), "{}: the decoy row was read", set.name());
        }
        // The models table as committed (Part R Amendment 3), whatever sits elsewhere.
        let committed = ["afb194527efa58dcccda418a5d7d10a08754b6879892c993c8c84da39d69ba30", "e8cda22388b7288ede382bae5f04183c5dd62d419ce51d35f354e8db8caee9fc"];
        assert_eq!(model_pins(&reg).unwrap(), committed);
        assert_eq!(model_pins(&doc).unwrap(), committed, "a table with the same first cells under another header is not read");
        let twice = format!("{doc}\n{MODELS_HEADER}\n|---|---|---|\n| M0 | z.onnx | {} |\n| M1 | z.onnx | {} |\n", committed[0], sha('c'));
        assert!(model_pins(&twice).unwrap_err().contains("2 Part E models tables"), "a second models table is refused");
        // The pins table as committed (Part E Amendment 5): one pin for each condition, whatever sits elsewhere.
        let committed = pins(&reg).unwrap();
        assert_eq!(committed.len(), CONDITIONS.len());
        for c in &CONDITIONS {
            assert!(pin(&committed, c).unwrap().frames > 0, "{} '{}'", c.set.name(), c.name);
        }
        let pin_rows = |s: char| CONDITIONS.iter().map(|c| format!("| {} | {} | 12 | {} | {} |\n", c.set.name(), c.name, sha(s), sha(s))).collect::<String>();
        let lookalike = format!("| set | condition | frames | sha | scripts |\n|---|---|---|---|---|\n{}\n{doc}", pin_rows('e'));
        assert_eq!(pins(&lookalike).unwrap(), committed, "a look-alike table under another header is not read");
        assert!(pins(&format!("{doc}\n{PINS_HEADER}\n|---|\n{}", pin_rows('f'))).unwrap_err().contains("2 Part E pins tables"), "a second pins table is refused");
    }

    /// The decisive frame is the last sighting before the true entry; the
    /// placement error is signed along the line of sight.
    #[test]
    fn the_decisive_frame_and_the_signed_error() {
        use PersonState as S;
        let truth = [Some(S::Walking), Some(S::Walking), Some(S::Walking), Some(S::InBathroom)];
        let seen = |r: bool| vec![person(1, r, PerceivedPosture::Walking, [0.0, 0.0])];
        assert_eq!(decisive(&truth, &[seen(true), seen(true), seen(false), vec![]]), Some(1));
        assert_eq!(decisive(&truth, &[seen(false), seen(false), seen(false), vec![]]), None);
        let (d, s) = placement_error([2.0, 0.0], [3.0, 0.0], [0.0, 0.0]);
        assert!((d - 1.0).abs() < 1e-6 && (s + 1.0).abs() < 1e-6, "nearer the camera: negative");
    }

    /// E.5's table, every combination: its four rows, and nothing for any
    /// combination it has no row for.
    #[test]
    fn the_decision_is_e5s_table() {
        use Decision::*;
        assert!(matches!(decide(true, false, true, false), Ships { model: 1, post: 1, .. }));
        assert!(matches!(decide(true, true, true, true), Ships { model: 1, post: 1, .. }));
        assert!(matches!(decide(false, false, false, true), Ships { model: 1, post: 0, .. }));
        assert!(matches!(decide(false, true, true, true), Ships { model: 1, post: 0, .. }));
        assert!(matches!(decide(false, true, false, false), Ships { model: 0, post: 1, .. }));
        assert!(matches!(decide(true, true, false, false), Ships { model: 0, post: 1, .. }));
        assert_eq!(decide(false, false, false, false), Nothing { why: "N-44's fix and the leaf both fail: phase C waits" });
        // No row: the fix passes with M1 and the leaf only under P0; the fix fails and the leaf passes only under P1.
        for (a, b, c, d) in [(true, false, false, true), (true, true, false, true), (false, false, true, false), (false, true, true, false), (true, false, false, false)] {
            assert!(matches!(decide(a, b, c, d), Nothing { why } if why.ends_with("nothing ships, and phase C waits")), "{a} {b} {c} {d}");
        }
    }
}
