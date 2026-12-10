//! A whole day for the Rosewood wing (8 residents), for the website's
//! "A day with Vigil" timeline. Linux simulation only.
//!
//! What each part is:
//! - Behaviour model (not physics): each resident's seeded routine over
//!   00:00-24:00 at 1 s resolution (`schedule`), the robot's day outside the
//!   episode (`robot`).
//! - Real product code: the alarm rules (vigil-care, `care`) on every
//!   resident's states; the breathing pipeline (vigil-radar, `radar`).
//! - Radar signal physics: the vigil-sim A121 model behind the pipeline.
//! - Resident 1's night window is apartment 1's own recording from the home
//!   run (vigil-wing), read from its file and spliced in (`episode`).
//!
//! Times are seconds after local midnight; distances metres; rates per minute.

pub mod assemble;
pub mod care;
pub mod check;
pub mod episode;
pub mod grid_search;
pub mod keyframes;
pub mod places;
pub mod provenance;
pub mod radar;
pub mod recorder;
pub mod residents;
pub mod robot;
pub mod schedule;
pub mod summaries;
pub mod timeline;
pub mod ward;

use episode::Episode;
use places::FloorPlan;
use rand::SeedableRng;
use rand_chacha::ChaCha8Rng;
use residents::Profile;
use timeline::Span;
use vigil_contract::{DayRecording, ResidentDay, Visit, VisitKind};
use vigil_core::state::Role;
use vigil_world::apartment::{self, Apartment};

/// Default seed of the published day (the date it was first generated).
pub const DEFAULT_SEED: u64 = 20_261_111;

/// Independent random streams per resident.
#[derive(Clone, Copy)]
enum Stream {
    Schedule = 1,
    Breathing = 2,
    Radar = 3,
}

fn sub_seed(seed: u64, resident: u32, stream: Stream) -> u64 {
    // Golden-ratio multiply spreads nearby seeds; resident and stream in separate bits.
    seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ ((resident as u64) << 32) ^ stream as u64
}

/// The seed of resident `number`'s schedule on the day with seed `day_seed`
/// (what `simulate(day_seed, …)` plans their routine with), so the home's
/// nights can follow the same routine as the day.
pub fn schedule_seed(day_seed: u64, number: u32) -> u64 {
    sub_seed(day_seed, number, Stream::Schedule)
}

/// The simulated day plus what the checks need.
pub struct Day {
    pub recording: DayRecording,
    pub episode: Episode,
    /// Merged internal timelines, in roster order.
    pub timelines: Vec<Vec<Span>>,
    pub roster: Vec<Profile>,
    /// The apartment's places and routes every room shares.
    pub floor_plan: FloorPlan,
    /// Each day-window breathing sample's respiration events over its truth
    /// window (radar::SampleEvents; --verbose prints them). Episode samples have none: the recording carries no respiration model.
    pub breathing_events: Vec<radar::SampleEvents>,
}

struct ResidentOut {
    /// The day windows' samples' respiration events (diagnostics).
    events: Vec<radar::SampleEvents>,
    day: ResidentDay,
    spans: Vec<Span>,
    visits: Vec<Visit>,
}

fn is_episode_resident(p: &Profile) -> bool {
    p.id() == episode::RESIDENT_ID
}

/// Resident 1's walker: the night round parks it by the armchair (where the
/// episode starts with it) until the episode at 02:10 [D: the story].
fn walker_story(apt: &Apartment, ep: &Episode, p: &Profile) -> care::AidModel {
    let pl = apt.places;
    let d = vigil_nav::geom::dist(pl.walker_start, pl.standing_at_bed);
    let parked = schedule::night_round_start_s(p.number) as f64;
    care::AidModel {
        away: vec![(parked, timeline::DAY_S as f64), (0.0, ep.start_s)],
        away_m: d,
    }
}

fn simulate_resident(
    p: &Profile,
    apt: &Apartment,
    fp: &FloorPlan,
    ep: &Episode,
    seed: u64,
) -> ResidentOut {
    let in_episode = is_episode_resident(p);
    let reserved = in_episode.then(|| ep.reserved());
    let skip = in_episode.then(|| (ep.start_s, ep.end_s()));
    let sched = schedule::build(p, fp, reserved, sub_seed(seed, p.number, Stream::Schedule));
    let spans = if in_episode {
        timeline::splice(&sched.spans, &ep.spans)
    } else {
        sched.spans
    };

    let aid = if in_episode {
        walker_story(apt, ep, p)
    } else {
        care::AidModel::default()
    };
    let mut events = care::run(p, &spans, &aid, skip);

    let mut rng = ChaCha8Rng::seed_from_u64(sub_seed(seed, p.number, Stream::Breathing));
    let mut model = radar::SleepBreathing::seeded(&mut rng);
    let radar_seed = sub_seed(seed, p.number, Stream::Radar);
    if in_episode {
        if let Some(r) = ep.sleeping_rate_bpm() {
            model = model.passing_through(ep.start_s, r);
        }
    }
    let (mut breathing, resp_events) = radar::sample_day(p, &apt.places, &spans, &model, skip, radar_seed);

    let mut visits = sched.visits;
    if in_episode {
        events.extend(ep.events.iter().cloned());
        breathing.extend(ep.breathing.iter().cloned());
        if let Some((a, b)) = ep.alarm_response() {
            visits.push(Visit {
                start_s: a as f32,
                end_s: b as f32,
                resident_id: p.id(),
                kind: VisitKind::AlarmResponse,
                who: episode_staff_id(ep)
                    .unwrap_or_else(|| schedule::staff::on_duty(p.number, a as u32)),
            });
        }
    }
    events.sort_by(|a, b| a.t.total_cmp(&b.t));
    breathing.sort_by(|a, b| a.t.total_cmp(&b.t));

    let carried_in = spans.first().map(|first| carried_in_s(p, fp, seed, first));
    let day = ResidentDay {
        info: p.info(),
        timeline: timeline::to_contract(&spans),
        carried_in_s: carried_in,
        sleep: summaries::sleep(&spans, &breathing, &p.node_id(), &care::config(p)),
        mobility: summaries::mobility(&spans, p.walk_speed_m_s),
        breathing,
        events,
        // The behaviour model's day: its numbers carry no product provenance.
        provenance: None,
        parameters: Vec::new(),
        episodes: Vec::new(),
    };
    ResidentOut { day, spans, visits, events: resp_events }
}

/// How long the day's first state had already lasted at 00:00, seconds.
/// The evening before day `seed` is day `seed - 1`'s plan, the rule the
/// home's routine nights use (vigil-wing routine.rs: night n is the evening
/// of day D + n and the morning of day D + n + 1). When that evening ends in
/// the same state (asleep in bed, typically), the state began at its last
/// span's start; otherwise it began at midnight.
fn carried_in_s(p: &Profile, fp: &FloorPlan, seed: u64, first: &Span) -> f32 {
    let evening = schedule::build(p, fp, None, sub_seed(seed.wrapping_sub(1), p.number, Stream::Schedule));
    let spans = timeline::compress(evening.spans);
    match spans.last() {
        Some(last) if last.act.state == first.act.state && last.act.asleep == first.act.asleep => {
            (timeline::DAY_S as f64 - last.start_s) as f32
        }
        _ => 0.0,
    }
}

/// The carer who answers the alarm in the episode.
fn episode_staff_id(ep: &Episode) -> Option<String> {
    ep.recording
        .frames
        .iter()
        .flat_map(|f| f.people.iter())
        .find(|p| p.role == Role::Staff)
        .map(|p| p.id.clone())
}

/// Simulate the whole ward around resident 1's `night` (apartment 1's
/// recording of the home run). Residents run in parallel (each is independent).
pub fn simulate(seed: u64, night: vigil_contract::Recording) -> Day {
    let apt = apartment::build();
    let fp = FloorPlan::new(&apt);
    let ep = Episode::from_recording(night, &fp);
    let roster = residents::roster();
    let outs: Vec<ResidentOut> = std::thread::scope(|s| {
        let handles: Vec<_> = roster
            .iter()
            .map(|p| {
                let (apt, fp, ep) = (&apt, &fp, &ep);
                s.spawn(move || simulate_resident(p, apt, fp, ep, seed))
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().expect("resident simulation panicked"))
            .collect()
    });
    let mut visits: Vec<Visit> = outs.iter().flat_map(|o| o.visits.iter().cloned()).collect();
    visits.sort_by(|a, b| a.start_s.total_cmp(&b.start_s));
    let first = roster
        .iter()
        .position(is_episode_resident)
        .expect("the roster has the episode's resident");
    let robot = robot::day(&ep, &outs[first].spans, &apt, &fp, episode::RESIDENT_ID);
    let recording = DayRecording {
        meta: recorder::meta(seed),
        layout: apt.layout.clone(),
        ward_name: ward::WARD_NAME.into(),
        rooms: ward::rooms(&roster),
        residents: outs.iter().map(|o| o.day.clone()).collect(),
        visits,
        robot,
        episodes: vec![recorder::episode_ref(&ep)],
        frames: Vec::new(),
    };
    Day {
        recording,
        episode: ep,
        breathing_events: outs.iter().flat_map(|o| o.events.iter().cloned()).collect(),
        timelines: outs.into_iter().map(|o| o.spans).collect(),
        roster,
        floor_plan: fp,
    }
}
