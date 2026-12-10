//! The bathroom door leaf's robustness check, as
//! docs/results/perception_door_leaf_preregistration.md fixes it: its door
//! conditions, Part B's scripted visits, the pins it scores against (§4)
//! and its measures (§5). vigil_perception_eval `--door-leaf-render` and
//! `--door-leaf-score` run it on the product path; nothing here renders or
//! runs a model.

use crate::episodes::{bathroom_visit_scripted, Episode, VisitScript, RATE_HZ};
use crate::metrics::SAME_PERSON_M;
use crate::stage::Lab;
use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;
use vigil_contract::door::{DOOR_CLOSED_RAD, DOOR_OPEN_RAD};
use vigil_contract::DoorFrame;
use vigil_core::state::PersonState;
use vigil_day::residents::BathDoorHabit;
use vigil_world::apartment::BATH_DOOR_ID;

/// The registration, repository-relative.
pub const REGISTRATION: &str = "docs/results/perception_door_leaf_preregistration.md";
/// The deployed model it is registered for (§3: VigilNet2 INT8,
/// perception/models/vigilnet_int8.onnx): its sha256 begins so.
pub const MODEL_SHA256_PREFIX: &str = "afb19452";
/// §5's bootstrap: resamples, seed, and the one-sided level of the bounds.
pub const RESAMPLES: usize = 2_000;
pub const BOOTSTRAP_SEED: u64 = 104;
pub const BOUND_LEVEL: f64 = 0.95;
/// §5 Part A thresholds [D, reasons there]: the recall drop's upper bound,
/// percentage points, and the false people's increase, per 1,000 frames.
pub const RECALL_DROP_MAX_PP: f64 = 1.0;
pub const FALSE_PEOPLE_INCREASE_MAX: f64 = 1.0;
/// Part A (§3): the validation set's 72 v2 episodes.
pub const PART_A_EPISODES: usize = 72;
/// Part B (§3): 8 residents × `VISIT_SEEDS` × 2 arrangements, visit k seeded
/// `VISIT_SEED_BASE + k`, but for the visits the tool's smoke test ran
/// before r2 (`EXCLUDED_VISITS`), each replaced by the same resident and
/// arrangement seeded `REPLACEMENT_SEED_BASE + k`. Smoke tests use only
/// `SMOKE_SEED_BASE + k` (`smoke_visits`). [D: three ranges clear of each
/// other and of the validation (5000) and test (9000) seeds.]
pub const VISIT_SEEDS: u64 = 3;
pub const VISIT_SEED_BASE: u64 = 7_000;
pub const EXCLUDED_VISITS: [u64; 4] = [0, 1, 6, 19];
pub const REPLACEMENT_SEED_BASE: u64 = 7_100;
pub const SMOKE_SEED_BASE: u64 = 7_500;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    A,
    B,
}

impl Part {
    pub fn name(self) -> &'static str {
        match self {
            Part::A => "A",
            Part::B => "B",
        }
    }
}

/// What the bathroom door is in every frame of a condition.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Door {
    /// No leaf: no door state in the frame, so the opening is drawn as a
    /// gap, as every frame before B27.
    Gap,
    /// The leaf at this angle in every frame.
    At(f32),
    /// The leaf as the episode's script turns it.
    Scripted,
}

/// One row of §3's conditions table.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Condition {
    pub part: Part,
    pub name: &'static str,
    pub door: Door,
}

impl Condition {
    /// Its cache directory's name, under the data directory.
    pub fn dir_name(&self) -> String {
        format!("door_leaf_{}_{}", self.part.name(), self.name.replace(' ', "_"))
    }

    pub fn is_control(&self) -> bool {
        self.door == Door::Gap
    }
}

/// §3's conditions, in its table's order; each part's control first.
pub const CONDITIONS: [Condition; 6] = [
    Condition { part: Part::A, name: "control", door: Door::Gap },
    Condition { part: Part::A, name: "closed", door: Door::At(DOOR_CLOSED_RAD) },
    Condition { part: Part::A, name: "ajar", door: Door::At(BathDoorHabit::AJAR_RAD) },
    Condition { part: Part::A, name: "open", door: Door::At(DOOR_OPEN_RAD) },
    Condition { part: Part::B, name: "control", door: Door::Gap },
    Condition { part: Part::B, name: "as scripted", door: Door::Scripted },
];

pub fn conditions(part: Part) -> impl Iterator<Item = &'static Condition> {
    CONDITIONS.iter().filter(move |c| c.part == part)
}

/// The episodes with the door of `door` in every frame: the same scenes,
/// only the door differs.
pub fn with_door(episodes: &[Episode], door: Door) -> Vec<Episode> {
    // Only the bathroom leaf: every other leaf stays at rest, as the World draws it.
    let mut out = episodes.to_vec();
    for f in out.iter_mut().flat_map(|e| e.frames.iter_mut()) {
        match door {
            Door::Gap => f.doors.retain(|d| d.id != BATH_DOOR_ID),
            Door::At(a) => match f.doors.iter_mut().find(|d| d.id == BATH_DOOR_ID) {
                Some(d) => d.open_rad = a,
                None => f.doors.insert(0, DoorFrame { id: BATH_DOOR_ID.into(), open_rad: a }),
            },
            Door::Scripted => {}
        }
    }
    out
}

/// Part B's 48 visits (§3), before body tracking: resident n (1–8), seed s
/// (0–2) and arrangement (training, then the held-out v1) give visit
/// k = ((n − 1)·3 + s)·2 + arrangement; odd visits play in the held-out
/// arrangement, as in every episode set. Visit k is "visitkk" seeded
/// `VISIT_SEED_BASE + k`, or, excluded after the smoke test, "visitkkr"
/// seeded `REPLACEMENT_SEED_BASE + k`.
pub fn visits(lab: &Lab) -> Result<Vec<Episode>, String> {
    visits_seeded(
        lab,
        |k| {
            if EXCLUDED_VISITS.contains(&k) {
                (REPLACEMENT_SEED_BASE + k, format!("visit{k:02}r"))
            } else {
                (VISIT_SEED_BASE + k, format!("visit{k:02}"))
            }
        },
        |_| VisitScript::PART_B,
    )
}

/// The smoke tests' visits: the same 48 slots, "smokekk" seeded
/// `SMOKE_SEED_BASE + k`, in no registered set.
pub fn smoke_visits(lab: &Lab) -> Result<Vec<Episode>, String> {
    visits_seeded(lab, |k| (SMOKE_SEED_BASE + k, format!("smoke{k:02}")), |_| VisitScript::PART_B)
}

/// Part B's 48 slots (`visits`), visit k seeded and named `seed_and_id(k)`
/// and played to `script(k)`.
pub fn visits_seeded(lab: &Lab, seed_and_id: impl Fn(u64) -> (u64, String), script: impl Fn(u64) -> VisitScript) -> Result<Vec<Episode>, String> {
    visits_seeded_n(lab, VISIT_SEEDS, seed_and_id, script)
}

/// `visits_seeded` with `seeds` seeds per resident and arrangement instead
/// of `VISIT_SEEDS` (Part E2's E-F: 6), visit k in the same order.
pub fn visits_seeded_n(lab: &Lab, seeds: u64, seed_and_id: impl Fn(u64) -> (u64, String), script: impl Fn(u64) -> VisitScript) -> Result<Vec<Episode>, String> {
    let held = crate::sampler::held_out_layout(&lab.layout)?;
    let mut out = Vec::new();
    for n in 1..=crate::sampler::RESIDENT_IDS as u64 {
        for s in 0..seeds {
            for (a, layout) in [&lab.layout, &held].into_iter().enumerate() {
                let k = ((n - 1) * seeds + s) * 2 + a as u64;
                let (seed, id) = seed_and_id(k);
                let mut rng = ChaCha8Rng::seed_from_u64(seed);
                let stage = lab.stage.for_layout(layout);
                out.push(bathroom_visit_scripted(&stage, layout, &format!("resident-{n}"), id, &mut rng, &script(k))?);
            }
        }
    }
    Ok(out)
}

/// The episode scripts as pinned (§4): per episode its id, kind, frames,
/// and the sha256 of its labels, its frames (people, objects, the door),
/// its layout and its camera installation variation.
pub fn scripts(episodes: &[Episode]) -> String {
    let sha = |b: Vec<u8>| crate::cloud_file::sha256_hex(&b);
    let json = |v: serde_json::Result<Vec<u8>>| v.expect("episodes serialise");
    episodes
        .iter()
        .map(|e| {
            format!(
                "{}\t{}\t{}\tlabels {}\tframes {}\tlayout {}\tvariation {}\n",
                e.id,
                e.kind,
                e.frames.len(),
                sha(json(serde_json::to_vec(&e.truth))),
                sha(json(serde_json::to_vec(&e.frames))),
                sha(json(serde_json::to_vec(&e.layout))),
                sha(format!("{:?}", e.variation).into_bytes())
            )
        })
        .collect()
}

/// The sha256 of `scripts(episodes)`, the bytes a render writes as
/// scripts.tsv: the one digest the render, the scorer's check and the plan
/// (`vigil_perception_eval --part-e-plan`) print and compare. `episodes` are
/// a condition's, its door applied (`with_door`).
pub fn scripts_sha256(episodes: &[Episode]) -> String {
    crate::cloud_file::sha256_hex(scripts(episodes).as_bytes())
}

/// §5 Part B, entry: `GONE_FRAMES` frames at the camera rate (the state
/// filter's "gone"), plus `CareConfig::debounce_s` (the care engine's).
pub fn entry_window_s() -> f32 {
    vigil_perception::state::GONE_FRAMES as f32 / RATE_HZ + vigil_care::CareConfig::part_e_registered().debounce_s
}

/// §5 Part B, return: `CONFIRM_FRAMES` frames (the state filter's new
/// posture), plus `debounce_s`.
pub fn return_window_s() -> f32 {
    vigil_perception::state::CONFIRM_FRAMES as f32 / RATE_HZ + vigil_care::CareConfig::part_e_registered().debounce_s
}

/// One pin of §4's table.
#[derive(Clone, Debug, PartialEq)]
pub struct Pin {
    pub part: String,
    pub condition: String,
    pub frames: usize,
    pub sha256: String,
}

const PINS_HEADER: &str = "| part | condition | frames | frames.u8 sha256 |";

/// §4's pins: the rows of the one table headed `PINS_HEADER`. A row with
/// an empty or malformed cell is refused.
pub fn pins(registration: &str) -> Result<Vec<Pin>, String> {
    let mut out = Vec::new();
    for (row, cells) in table_rows(registration, PINS_HEADER, "pins")? {
        let [part, condition, frames, sha256] = &cells[..] else {
            return Err(format!("pins row '{row}': not four cells"));
        };
        let frames = frame_count(frames).ok_or(format!("pins row '{row}': no frame count (not pinned yet?)"))?;
        if !is_sha256(sha256) {
            return Err(format!("pins row '{row}': no sha256"));
        }
        out.push(Pin { part: part.clone(), condition: condition.clone(), frames, sha256: sha256.clone() });
    }
    Ok(out)
}

/// The rows of the one table in `doc` headed `header` (a `what` table),
/// each with its trimmed cells; refused unless there is exactly one.
pub fn table_rows(doc: &str, header: &str, what: &str) -> Result<Vec<(String, Vec<String>)>, String> {
    let lines: Vec<&str> = doc.lines().map(str::trim).collect();
    let at: Vec<usize> = lines.iter().enumerate().filter(|(_, l)| **l == header).map(|(i, _)| i).collect();
    let [head] = at[..] else {
        return Err(format!("the registration has {} {what} tables ('{header}'), not one", at.len()));
    };
    Ok(lines[head + 2..]
        .iter()
        .take_while(|l| l.starts_with('|'))
        .map(|row| (row.to_string(), row.trim_matches('|').split('|').map(|c| c.trim().to_string()).collect()))
        .collect())
}

/// A pinned frame count ("19,042").
pub fn frame_count(cell: &str) -> Option<usize> {
    cell.replace(',', "").parse().ok()
}

/// A sha256 as pinned: 64 lower-case hex digits.
pub fn is_sha256(cell: &str) -> bool {
    cell.len() == 64 && cell.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

/// The pin of condition `c`.
pub fn pin<'a>(pins: &'a [Pin], c: &Condition) -> Result<&'a Pin, String> {
    let mut hit = pins.iter().filter(|p| p.part == c.part.name() && p.condition == c.name);
    match (hit.next(), hit.next()) {
        (Some(p), None) => Ok(p),
        (None, _) => Err(format!("§4 pins nothing for part {} '{}'", c.part.name(), c.name)),
        _ => Err(format!("§4 pins part {} '{}' twice", c.part.name(), c.name)),
    }
}

/// People counts over frames: true people in the camera's room, those
/// matched, and perceived people matched to nobody.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Counts {
    pub frames: u64,
    pub truth: u64,
    pub matched: u64,
    pub false_people: u64,
}

impl Counts {
    pub fn add(&mut self, o: &Counts) {
        self.frames += o.frames;
        self.truth += o.truth;
        self.matched += o.matched;
        self.false_people += o.false_people;
    }

    /// Pooled recall (1 with no true person).
    pub fn recall(&self) -> f64 {
        if self.truth == 0 {
            1.0
        } else {
            self.matched as f64 / self.truth as f64
        }
    }

    pub fn false_per_1000(&self) -> f64 {
        1000.0 * self.false_people as f64 / self.frames.max(1) as f64
    }

    pub fn sum(v: &[Counts]) -> Counts {
        v.iter().fold(Counts::default(), |mut s, c| {
            s.add(c);
            s
        })
    }
}

/// One frame (§5 Part A): the true people's floor positions against the
/// perceived people's (None: no floor position), matched one to one within
/// `SAME_PERSON_M`, the nearest pair first. A perceived person without a
/// position matches nobody.
pub fn frame_match(truth: &[[f32; 2]], seen: &[Option<[f32; 2]>]) -> Counts {
    let matched = frame_pairs(truth, seen).len() as u64;
    Counts { frames: 1, truth: truth.len() as u64, matched, false_people: (seen.len() as u64) - matched }
}

/// `frame_match`'s pairs: (true person, perceived person), one to one
/// within `SAME_PERSON_M`, the nearest pair first.
pub fn frame_pairs(truth: &[[f32; 2]], seen: &[Option<[f32; 2]>]) -> Vec<(usize, usize)> {
    let mut pairs: Vec<(f32, usize, usize)> = Vec::new();
    for (i, t) in truth.iter().enumerate() {
        for (j, s) in seen.iter().enumerate() {
            if let Some(s) = s {
                let d = (t[0] - s[0]).hypot(t[1] - s[1]);
                if d <= SAME_PERSON_M {
                    pairs.push((d, i, j));
                }
            }
        }
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    let (mut used_t, mut used_s) = (vec![false; truth.len()], vec![false; seen.len()]);
    let mut out = Vec::new();
    for (_, i, j) in pairs {
        if !used_t[i] && !used_s[j] {
            used_t[i] = true;
            used_s[j] = true;
            out.push((i, j));
        }
    }
    out
}

/// What the perceiver reports in one frame: per perceived person, whether
/// it takes them for the resident, and their floor position (None: none).
pub type Seen = Vec<(bool, Option<[f32; 2]>)>;

/// An episode's people counts (§5 Part A): in each frame the true people in
/// the camera's room (`stage::CAMERA_ROOM`) against everyone the perceiver
/// reports (`seen`, per frame).
pub fn people_counts(e: &Episode, seen: &[Seen]) -> Counts {
    let room = e.layout.rooms.iter().find(|x| x.id == crate::stage::CAMERA_ROOM).expect("the camera's room");
    let mut c = Counts::default();
    for (f, s) in e.frames.iter().zip(seen) {
        let truth: Vec<[f32; 2]> = f.people.iter().map(|p| p.position).filter(|p| room.contains(*p)).collect();
        let s: Vec<Option<[f32; 2]>> = s.iter().map(|x| x.1).collect();
        c.add(&frame_match(&truth, &s));
    }
    c
}

/// One visit scored (`score_visit`): the episode's frames, the resident's
/// true state and the care engine's confirmed state per frame, and what the
/// perceiver reports (`seen`), from which the perceived resident's distance
/// to the true one.
pub fn visit_of(e: &Episode, truth: &[Option<PersonState>], confirmed: &[Option<PersonState>], seen: &[Seen]) -> Result<Visit, String> {
    let gap = resident_gaps(e, seen)?;
    let t: Vec<f32> = e.frames.iter().map(|f| f.t).collect();
    score_visit(&t, truth, confirmed, &gap).map_err(|why| format!("{}: {why}", e.id))
}

/// Per frame, the perceived resident's distance to the true one (None: no
/// perceived resident with a position, or no resident in the scene).
pub fn resident_gaps(e: &Episode, seen: &[Seen]) -> Result<Vec<Option<f32>>, String> {
    if seen.len() != e.frames.len() {
        return Err(format!("{}: {} frames, {} perceived", e.id, e.frames.len(), seen.len()));
    }
    Ok(e.frames
        .iter()
        .zip(seen)
        .map(|(f, s)| {
            let truth = f.people.iter().find(|p| p.role == vigil_core::state::Role::Resident)?.position;
            let at = s.iter().find(|(resident, _)| *resident)?.1?;
            Some((at[0] - truth[0]).hypot(at[1] - truth[1]))
        })
        .collect())
}

/// Frames in which a true person stands within the World's body radius
/// (vigil-day `places::PERSON_CLEARANCES_M`, its first) of the door's leaf
/// at the frame's angle (§6, reported).
pub fn frames_near_leaf(episodes: &[Episode]) -> usize {
    let r = vigil_day::places::PERSON_CLEARANCES_M[0];
    episodes
        .iter()
        .map(|e| {
            let leaf = vigil_contract::door::leaf_frame(&e.layout, BATH_DOOR_ID);
            e.frames
                .iter()
                .filter(|f| {
                    leaf.zip(f.doors.iter().find(|d| d.id == BATH_DOOR_ID)).is_some_and(|(l, d)| {
                        let b = l.at(d.open_rad);
                        f.people.iter().any(|p| b.distance_to(p.position) < r)
                    })
                })
                .count()
        })
        .sum()
}

/// The recall drop from `control` to `cond`, percentage points.
pub fn recall_drop_pp(control: &Counts, cond: &Counts) -> f64 {
    100.0 * (control.recall() - cond.recall())
}

/// The false people's increase from `control` to `cond`, per 1,000 frames.
pub fn false_increase_per_1000(control: &Counts, cond: &Counts) -> f64 {
    cond.false_per_1000() - control.false_per_1000()
}

/// A paired measure's point estimate and its one-sided upper bound (§5):
/// `RESAMPLES` resamples of the episodes with replacement, seeded
/// `BOOTSTRAP_SEED`, the same episodes drawn for both conditions; the bound
/// is the ⌈`BOUND_LEVEL`·`RESAMPLES`⌉-th smallest resampled value.
pub fn paired_bound(control: &[Counts], cond: &[Counts], stat: fn(&Counts, &Counts) -> f64) -> (f64, f64) {
    assert_eq!(control.len(), cond.len(), "paired on the same episodes");
    let n = control.len();
    let point = stat(&Counts::sum(control), &Counts::sum(cond));
    if n == 0 {
        return (point, point);
    }
    let mut rng = ChaCha8Rng::seed_from_u64(BOOTSTRAP_SEED);
    let mut v: Vec<f64> = (0..RESAMPLES)
        .map(|_| {
            let (mut a, mut b) = (Counts::default(), Counts::default());
            for _ in 0..n {
                let k = rng.gen_range(0..n);
                a.add(&control[k]);
                b.add(&cond[k]);
            }
            stat(&a, &b)
        })
        .collect();
    v.sort_by(f64::total_cmp);
    let rank = (BOUND_LEVEL * RESAMPLES as f64).ceil() as usize;
    (point, v[rank.clamp(1, RESAMPLES) - 1])
}

/// How many times the care engine's confirmed state becomes `state`.
pub fn onsets(confirmed: &[Option<PersonState>], state: PersonState) -> u32 {
    let mut prev = None;
    let mut n = 0;
    for &c in confirmed {
        n += u32::from(c == Some(state) && prev != Some(state));
        prev = c;
    }
    n
}

/// One Part B visit scored (§5), times from the frames' clock.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Visit {
    /// The care engine's `InBathroom` within `entry_window_s` of the first
    /// frame whose truth is `InBathroom`.
    pub entry: bool,
    /// And held without interruption until the first frame after it whose
    /// truth is not `InBathroom` (the true exit).
    pub held: bool,
    /// `InBathroom` at the true exit, left within `return_window_s` of it;
    /// `identity`: where it is left, the perceived resident within
    /// `SAME_PERSON_M` of the true one. A return needs both.
    pub left: bool,
    pub identity: bool,
    /// When the care engine's `InBathroom` began relative to the true entry
    /// (negative: before), and when it was left after the true exit, s.
    pub entry_after_s: Option<f32>,
    pub return_after_s: Option<f32>,
}

impl Visit {
    pub fn returned(&self) -> bool {
        self.left && self.identity
    }

    /// The identity was judged: the care engine was in `InBathroom` at the
    /// true exit and left it (`return_after_s`). Elsewhere `identity` is
    /// false only because nothing was judged.
    pub fn identity_judged(&self) -> bool {
        self.return_after_s.is_some()
    }
}

/// Score one visit: per frame its time `t`, the resident's true state,
/// the care engine's confirmed state, and the distance from the perceived
/// resident to the true one (None: no perceived resident with a position).
/// The truth must have exactly one stretch of `InBathroom`, ending before
/// the last frame.
pub fn score_visit(t: &[f32], truth: &[Option<PersonState>], confirmed: &[Option<PersonState>], resident_gap_m: &[Option<f32>]) -> Result<Visit, String> {
    let n = t.len();
    if truth.len() != n || confirmed.len() != n || resident_gap_m.len() != n {
        return Err("a visit's frames, truth, states and gaps differ in length".into());
    }
    let inside = |s: &Option<PersonState>| *s == Some(PersonState::InBathroom);
    let e = truth.iter().position(inside).ok_or("the visit's truth is never InBathroom")?;
    let x = e + truth[e..].iter().position(|s| !inside(s)).ok_or("the visit's truth stays InBathroom to its end")?;
    if truth[x..].iter().any(inside) {
        return Err("the visit's truth is InBathroom twice".into());
    }
    let eps = 1e-3;
    let within = |k: usize, from: usize, w: f32| t[k] - t[from] <= w + eps;
    let mut v = Visit::default();
    if let Some((k, start)) = entry_stretch(t, confirmed, e) {
        v.entry = true;
        v.entry_after_s = Some(t[start] - t[e]);
        v.held = confirmed[k..x].iter().all(inside);
    }
    if inside(&confirmed[x - 1]) {
        if let Some(k) = (x..n).find(|&k| !inside(&confirmed[k])) {
            v.return_after_s = Some(t[k] - t[x]);
            v.left = within(k, x, return_window_s());
            v.identity = resident_gap_m[k].is_some_and(|g| g <= SAME_PERSON_M);
        }
    }
    Ok(v)
}

/// The entry rule (§5 Part B): the care engine's InBathroom stretch that is
/// on at the true entry (frame `e`) or starts within `entry_window_s` after
/// it, as (its first frame in that window, its first frame). None: no entry.
pub fn entry_stretch(t: &[f32], confirmed: &[Option<PersonState>], e: usize) -> Option<(usize, usize)> {
    let inside = |s: &Option<PersonState>| *s == Some(PersonState::InBathroom);
    let k = (e..t.len().min(confirmed.len())).take_while(|&k| t[k] - t[e] <= entry_window_s() + 1e-3).find(|&k| inside(&confirmed[k]))?;
    Some((k, (0..=k).rev().take_while(|&j| inside(&confirmed[j])).last().unwrap_or(k)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::episodes::bathroom_visit;
    use PersonState as S;

    /// The windows are the product's constants: 3 frames at 5 Hz plus
    /// 0.5 s, and 5 frames plus 0.5 s.
    #[test]
    fn the_windows_come_from_the_product_constants() {
        assert!((entry_window_s() - 1.1).abs() < 1e-6, "{}", entry_window_s());
        assert!((return_window_s() - 1.5).abs() < 1e-6, "{}", return_window_s());
    }

    fn table(rows: &str) -> String {
        format!("## 4. Frames\n\n{PINS_HEADER}\n|---|---|---|---|\n{rows}\n## 5. Measures\n")
    }

    const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    /// The pins are read from §4's one table; an unfilled, malformed or
    /// doubled pin, or a second table, is refused.
    #[test]
    fn the_scorer_reads_the_pins_and_refuses_unpinned_conditions() {
        let full = table(&CONDITIONS.iter().map(|c| format!("| {} | {} | 19,042 | {SHA} |\n", c.part.name(), c.name)).collect::<String>());
        let p = pins(&full).unwrap();
        assert_eq!(p.len(), 6);
        for c in &CONDITIONS {
            assert_eq!(pin(&p, c).unwrap(), &Pin { part: c.part.name().into(), condition: c.name.into(), frames: 19_042, sha256: SHA.into() });
        }
        let empty = table("| A | control | | |\n");
        assert!(pins(&empty).unwrap_err().contains("not pinned yet"), "{:?}", pins(&empty));
        let upper = table(&format!("| A | control | 12 | {} |\n", SHA.to_uppercase()));
        assert!(pins(&upper).unwrap_err().contains("no sha256"));
        assert!(pins("no table here").unwrap_err().contains("0 pins tables"));
        assert!(pins(&format!("{full}{full}")).unwrap_err().contains("2 pins tables"));
        let some = pins(&table(&format!("| A | control | 12 | {SHA} |\n| A | control | 12 | {SHA} |\n"))).unwrap();
        assert!(pin(&some, &CONDITIONS[0]).unwrap_err().contains("twice"));
        assert!(pin(&some, &CONDITIONS[1]).unwrap_err().contains("pins nothing"));
    }

    /// The registration has the one pins table, a row for each condition in
    /// §3's order, filled or not.
    #[test]
    fn the_registration_has_a_pin_row_for_each_condition() {
        let reg = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../", "docs/results/perception_door_leaf_preregistration.md")).unwrap();
        let lines: Vec<&str> = reg.lines().map(str::trim).collect();
        let heads: Vec<usize> = lines.iter().enumerate().filter(|(_, l)| **l == PINS_HEADER).map(|(i, _)| i).collect();
        assert_eq!(heads.len(), 1, "one pins table");
        for (k, c) in CONDITIONS.iter().enumerate() {
            let row = lines[heads[0] + 2 + k];
            assert!(row.starts_with(&format!("| {} | {} |", c.part.name(), c.name)), "row {k}: {row}");
        }
    }

    /// One to one, the nearest pair first, within 1 m; a perceived person
    /// without a floor position matches nobody.
    #[test]
    fn people_match_one_to_one_nearest_first_within_a_metre() {
        // Two true people 0.6 m apart, one figure between them nearer the second.
        let c = frame_match(&[[0.0, 0.0], [0.6, 0.0]], &[Some([0.4, 0.0])]);
        assert_eq!(c, Counts { frames: 1, truth: 2, matched: 1, false_people: 0 });
        // Nearest first: the figure at 0.1 takes the first person, the one at 0.5 the second.
        let c = frame_match(&[[0.0, 0.0], [0.6, 0.0]], &[Some([0.5, 0.0]), Some([0.1, 0.0])]);
        assert_eq!((c.matched, c.false_people), (2, 0));
        let c = frame_match(&[[0.0, 0.0]], &[Some([1.01, 0.0]), None]);
        assert_eq!(c, Counts { frames: 1, truth: 1, matched: 0, false_people: 2 });
        assert_eq!(frame_match(&[], &[]).recall(), 1.0);
    }

    fn counts(matched: u64, false_people: u64) -> Counts {
        Counts { frames: 100, truth: 100, matched, false_people }
    }

    /// Identical conditions bound at 0; the bound sits at or above the point
    /// estimate for a spread-out drop, is the same on every run, and pairs
    /// the episodes (a constant shift has no spread).
    #[test]
    fn the_paired_bootstrap_bounds_the_drop_from_above() {
        let control: Vec<Counts> = (0..40).map(|k| counts(90 + k % 10, k % 3)).collect();
        assert_eq!(paired_bound(&control, &control, recall_drop_pp), (0.0, 0.0));
        assert_eq!(paired_bound(&control, &control, false_increase_per_1000), (0.0, 0.0));
        let shifted: Vec<Counts> = control.iter().map(|c| counts(c.matched - 1, c.false_people + 1)).collect();
        let (p, b) = paired_bound(&control, &shifted, recall_drop_pp);
        assert!((p - 1.0).abs() < 1e-9 && (b - 1.0).abs() < 1e-9, "{p} {b}");
        let (p, b) = paired_bound(&control, &shifted, false_increase_per_1000);
        assert!((p - 10.0).abs() < 1e-9 && (b - 10.0).abs() < 1e-9, "{p} {b}");
        let uneven: Vec<Counts> = control.iter().enumerate().map(|(k, c)| counts(c.matched - (k % 4 == 0) as u64 * 4, c.false_people)).collect();
        let (p, b) = paired_bound(&control, &uneven, recall_drop_pp);
        assert!(b > p && p > 0.0, "{p} {b}");
        assert_eq!(paired_bound(&control, &uneven, recall_drop_pp), (p, b), "seeded");
    }

    #[test]
    fn onsets_count_each_time_the_state_begins() {
        let s = [None, Some(S::InBathroom), Some(S::InBathroom), Some(S::Walking), Some(S::InBathroom), None];
        assert_eq!(onsets(&s, S::InBathroom), 2);
        assert_eq!(onsets(&s, S::Walking), 1);
    }

    /// A visit at 5 Hz: truth in the bathroom on frames 10–29.
    fn visit(confirmed: &[(usize, usize)], gap: f32) -> Result<Visit, String> {
        let t: Vec<f32> = (0..50).map(|i| i as f32 / RATE_HZ).collect();
        let truth: Vec<Option<S>> = (0..50).map(|i| Some(if (10..30).contains(&i) { S::InBathroom } else { S::Walking })).collect();
        let c: Vec<Option<S>> = (0..50).map(|i| Some(if confirmed.iter().any(|&(a, b)| (a..b).contains(&i)) { S::InBathroom } else { S::Walking })).collect();
        score_visit(&t, &truth, &c, &vec![Some(gap); 50])
    }

    /// Entry within 1.1 s (frame 15 is 1.0 s after 10; 16 is 1.2 s), held
    /// until the true exit, left within 1.5 s (frame 37 is 1.4 s after 30;
    /// 38 is 1.6 s), the resident within 1 m where it is left.
    #[test]
    fn a_visit_is_scored_on_the_product_windows() {
        let v = visit(&[(15, 37)], 0.3).unwrap();
        assert!(v.entry && v.held && v.left && v.identity && v.returned(), "{v:?}");
        assert!((v.entry_after_s.unwrap() - 1.0).abs() < 1e-5 && (v.return_after_s.unwrap() - 1.4).abs() < 1e-5, "{v:?}");
        let late = visit(&[(16, 37)], 0.3).unwrap();
        assert!(!late.entry && !late.held && late.returned(), "{late:?}");
        let early = visit(&[(8, 37)], 0.3).unwrap();
        assert!(early.entry && early.held && (early.entry_after_s.unwrap() + 0.4).abs() < 1e-5, "{early:?}");
        let broken = visit(&[(12, 20), (21, 37)], 0.3).unwrap();
        assert!(broken.entry && !broken.held && broken.returned(), "{broken:?}");
        let slow = visit(&[(12, 38)], 0.3).unwrap();
        assert!(slow.held && !slow.left && !slow.returned(), "{slow:?}");
        let lost = visit(&[(12, 34)], 1.2).unwrap();
        assert!(lost.left && !lost.identity && !lost.returned(), "{lost:?}");
        let gone = visit(&[(12, 25)], 0.3).unwrap();
        assert!(!gone.held && !gone.left && gone.return_after_s.is_none(), "{gone:?}");
        let never = visit(&[(12, 50)], 0.3).unwrap();
        assert!(never.held && !never.returned(), "{never:?}");
    }

    /// The identity is judged only where the return is reached: kept or
    /// lost there; a visit not in `InBathroom` at the true exit, or never
    /// leaving it, has nothing judged.
    #[test]
    fn the_identity_is_judged_only_where_the_return_is_reached() {
        let kept = visit(&[(15, 37)], 0.3).unwrap();
        let lost = visit(&[(12, 34)], 1.2).unwrap();
        let gone = visit(&[(12, 25)], 0.3).unwrap();
        let never = visit(&[(12, 50)], 0.3).unwrap();
        assert!(kept.identity_judged() && kept.identity);
        assert!(lost.identity_judged() && !lost.identity);
        assert!(!gone.identity_judged() && !never.identity_judged());
    }

    #[test]
    fn a_visit_needs_one_stretch_in_the_bathroom() {
        let t = [0.0, 0.2, 0.4, 0.6];
        let c = [None; 4];
        let g = [None; 4];
        let none = [Some(S::Walking); 4];
        assert!(score_visit(&t, &none, &c, &g).is_err());
        let twice = [Some(S::InBathroom), Some(S::Walking), Some(S::InBathroom), Some(S::Walking)];
        assert!(score_visit(&t, &twice, &c, &g).unwrap_err().contains("twice"));
        let to_end = [Some(S::Walking), Some(S::InBathroom), Some(S::InBathroom), Some(S::InBathroom)];
        assert!(score_visit(&t, &to_end, &c, &g).unwrap_err().contains("to its end"));
    }

    /// On a built visit: a perceiver that reports every true person in the
    /// camera's room 0.1 m off has recall 1 and no false person; a care
    /// engine 0.6 s behind the truth scores entry, hold and return; the same
    /// figure not taken for the resident loses the return. A person on the
    /// leaf is counted near it, and nobody is near a leaf that is not there.
    #[test]
    fn the_visit_is_scored_from_what_the_perceiver_reports() {
        let lab = Lab::world().unwrap();
        let e = bathroom_visit(&lab.stage, &lab.layout, "resident-2", "v".into(), &mut ChaCha8Rng::seed_from_u64(1)).unwrap();
        let room = lab.layout.rooms.iter().find(|r| r.id == crate::stage::CAMERA_ROOM).unwrap();
        let resident = |f: &vigil_contract::WorldFrame| f.people.iter().find(|p| p.role == vigil_core::state::Role::Resident).unwrap().clone();
        let seen: Vec<Seen> = e.frames.iter().map(|f| f.people.iter().filter(|p| room.contains(p.position)).map(|p| (true, Some([p.position[0] + 0.1, p.position[1]]))).collect()).collect();
        let c = people_counts(&e, &seen);
        let in_room = e.frames.iter().filter(|f| room.contains(resident(f).position)).count() as u64;
        assert_eq!(c, Counts { frames: e.frames.len() as u64, truth: in_room, matched: in_room, false_people: 0 });
        assert!(in_room > 0 && in_room < e.frames.len() as u64);
        let truth: Vec<Option<S>> = e.frames.iter().map(|f| Some(resident(f).truth_state)).collect();
        let late: Vec<Option<S>> = (0..truth.len()).map(|i| truth[i.saturating_sub(3)]).collect();
        let v = visit_of(&e, &truth, &late, &seen).unwrap();
        assert!(v.entry && v.held && v.returned(), "{v:?}");
        assert!((v.entry_after_s.unwrap() - 0.6).abs() < 1e-4 && (v.return_after_s.unwrap() - 0.6).abs() < 1e-4, "{v:?}");
        let staff: Vec<Seen> = seen.iter().map(|s| s.iter().map(|x| (false, x.1)).collect()).collect();
        let lost = visit_of(&e, &truth, &late, &staff).unwrap();
        assert!(lost.left && !lost.identity, "{lost:?}");
        assert!(visit_of(&e, &truth, &late, &seen[1..]).is_err());
        let mut on_leaf = e.clone();
        on_leaf.frames.truncate(3);
        let leaf = vigil_contract::door::leaf_frame(&e.layout, BATH_DOOR_ID).unwrap().at(DOOR_OPEN_RAD);
        on_leaf.frames[1].people[0].position = leaf.centre;
        assert_eq!(frames_near_leaf(&with_door(std::slice::from_ref(&on_leaf), Door::At(DOOR_OPEN_RAD))), 1);
        assert_eq!(frames_near_leaf(&with_door(&[on_leaf], Door::Gap)), 0);
    }

    /// The conditions only change the door: the control has none, a fixed
    /// angle is in every frame, and the scripted door is left as built.
    #[test]
    fn each_condition_differs_only_by_the_door() {
        let lab = Lab::world().unwrap();
        let v = visits(&lab).unwrap();
        assert_eq!(v.len(), 48, "8 residents × 3 seeds × 2 arrangements");
        for (k, e) in v.iter().enumerate() {
            let replaced = EXCLUDED_VISITS.contains(&(k as u64));
            assert_eq!(e.id, format!("visit{k:02}{}", if replaced { "r" } else { "" }));
            assert_eq!(e.layout == lab.layout, k % 2 == 0, "{}", e.id);
        }
        // The smoke tests' visits share no script with the registered ones,
        // and each replacement differs from the visit it replaces.
        let smoke = smoke_visits(&lab).unwrap();
        let line = |e: &Episode| scripts(std::slice::from_ref(e)).split_once('\t').unwrap().1.to_string();
        let registered: std::collections::HashSet<String> = v.iter().map(line).collect();
        assert!(smoke.iter().all(|e| !registered.contains(&line(e))));
        for &k in &EXCLUDED_VISITS {
            let mut rng = ChaCha8Rng::seed_from_u64(VISIT_SEED_BASE + k);
            let layout = if k % 2 == 0 { lab.layout.clone() } else { crate::sampler::held_out_layout(&lab.layout).unwrap() };
            let n = k / (2 * VISIT_SEEDS) + 1;
            let old = bathroom_visit(&lab.stage.for_layout(&layout), &layout, &format!("resident-{n}"), "old".into(), &mut rng).unwrap();
            assert_ne!(line(&old), line(&v[k as usize]), "visit {k} replaced");
            assert_eq!(old.frames[0].people[0].id, v[k as usize].frames[0].people[0].id, "visit {k}: the same resident");
        }
        let few = &v[..2];
        for c in &CONDITIONS {
            let w = with_door(few, c.door);
            for (a, b) in few.iter().zip(&w) {
                for (fa, fb) in a.frames.iter().zip(&b.frames) {
                    assert_eq!((&fa.people, &fa.objects, fa.t), (&fb.people, &fb.objects, fb.t));
                    match c.door {
                        Door::Gap => assert!(fb.doors.iter().all(|d| d.id != BATH_DOOR_ID)),
                        Door::At(x) => assert_eq!(fb.doors[0], DoorFrame { id: BATH_DOOR_ID.into(), open_rad: x }),
                        Door::Scripted => assert_eq!(fa.doors, fb.doors),
                    }
                    // Every other leaf, at rest, is the same in every condition.
                    match c.door {
                        Door::Gap => assert_eq!(fb.doors[..], fa.doors[1..]),
                        _ => assert_eq!(fb.doors[1..], fa.doors[1..]),
                    }
                }
            }
        }
        let names: Vec<String> = CONDITIONS.iter().map(Condition::dir_name).collect();
        assert_eq!(names[5], "door_leaf_B_as_scripted");
        assert!(CONDITIONS.iter().filter(|c| c.is_control()).count() == 2 && conditions(Part::A).count() == 4);
        let s = scripts(few);
        assert_eq!(s.lines().count(), 2);
        assert_ne!(scripts(&with_door(few, Door::Gap)), s, "the script digest covers the door");
    }

    /// The scripts digest the render, the scorer and the plan share is the
    /// sha256 of the string `scripts` returns, the bytes the render writes
    /// as scripts.tsv, and it covers the door.
    #[test]
    fn the_scripts_digest_is_the_sha256_of_the_scripts_written() {
        let lab = Lab::world().unwrap();
        let eps = visits(&lab).unwrap();
        let few = &eps[..2];
        assert_eq!(scripts_sha256(few), crate::cloud_file::sha256_hex(scripts(few).as_bytes()));
        assert_ne!(scripts_sha256(&with_door(few, Door::Gap)), scripts_sha256(few));
    }
}
