//! Resident 1's night (apartment 1 of the home run, 10 Hz) placed into their day.
//!
//! The episode is the home's own recording, not a copy or a second
//! simulation: `vigil_wing_record` writes apartment 1's Recording (the one
//! the website's Twin plays), and the day reads that file (`load`). Its
//! frames' true states become resident 1's timeline over the night window
//! (frame t + the recording's start clock), and its events, breathing
//! samples and robot modes are shifted onto the day clock, so the day, the
//! Twin and the wing cannot disagree for resident 1.

use crate::places::FloorPlan;
use crate::schedule::Reserved;
use crate::timeline::{compress, Act, Room, Span};
use std::path::Path;
use vigil_contract::{BreathingSample, CareEvent, EventKind, Recording, RobotMode, WorldFrame};
use vigil_core::state::PersonState;

/// The episode's resident.
pub const RESIDENT_ID: &str = "resident-1";
/// Website path of the episode file (apartment 1's recording of the home run, gzipped).
pub const FILE: &str = "recordings/wing_night_apt-1.json.gz";

/// A recording file's JSON, plain or gzip (vigil_contract::fixtures::read_recording).
pub fn read_recording(path: &Path) -> Result<Recording, String> {
    vigil_contract::fixtures::read_recording(path).map_err(|e| e.to_string())
}

/// A run of one robot mode, seconds after midnight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModeSpan {
    pub start_s: f64,
    pub end_s: f64,
    pub mode: RobotMode,
}

pub struct Episode {
    pub recording: Recording,
    /// Wall clock of the episode's t = 0, seconds after midnight.
    pub start_s: f64,
    pub duration_s: f64,
    /// The resident's states on the day clock, at frame resolution.
    pub spans: Vec<Span>,
    /// Alerts, alarms, robot and staff events (no StateChanged), day clock.
    pub events: Vec<CareEvent>,
    /// Breathing samples of both radars, day clock.
    pub breathing: Vec<BreathingSample>,
    /// Robot modes, day clock.
    pub robot: Vec<ModeSpan>,
}

impl Episode {
    /// Resident 1's night from apartment 1's recording file (plain or gzip JSON).
    pub fn load(path: &Path, fp: &FloorPlan) -> Result<Episode, String> {
        let rec = read_recording(path)?;
        if !rec.residents.iter().any(|r| r.id == RESIDENT_ID) {
            return Err(format!("{}: not {RESIDENT_ID}'s apartment recording", path.display()));
        }
        Ok(Episode::from_recording(rec, fp))
    }

    pub fn from_recording(rec: Recording, fp: &FloorPlan) -> Episode {
        let start_s = rec.meta.start_clock_s as f64;
        let duration_s = rec.meta.duration_s as f64;
        let day = |t: f32| day_t(start_s, t);
        let spans = resident_spans(&rec.frames, start_s, duration_s, fp);
        let events = rec
            .events
            .iter()
            .filter(|e| e.kind != EventKind::StateChanged)
            .map(|e| CareEvent {
                t: day(e.t) as f32,
                ..e.clone()
            })
            .collect();
        let breathing = rec
            .breathing
            .iter()
            .map(|b| BreathingSample {
                t: day(b.t) as f32,
                ..b.clone()
            })
            .collect();
        let robot = robot_modes(&rec.frames, start_s, duration_s);
        Episode {
            recording: rec,
            start_s,
            duration_s,
            spans,
            events,
            breathing,
            robot,
        }
    }

    pub fn end_s(&self) -> f64 {
        self.start_s + self.duration_s
    }

    /// The window the day schedule keeps free for the episode.
    pub fn reserved(&self) -> Reserved {
        Reserved {
            start_s: self.start_s.floor() as u32,
            end_s: self.end_s().ceil() as u32,
        }
    }

    pub fn contains(&self, t_s: f64) -> bool {
        (self.start_s..self.end_s()).contains(&t_s)
    }

    /// Day-clock time of the first event of a kind.
    pub fn first(&self, kind: EventKind) -> Option<f64> {
        self.events
            .iter()
            .find(|e| e.kind == kind)
            .map(|e| e.t as f64)
    }

    /// Staff with the resident: from StaffArrived to Resolved, day clock.
    pub fn alarm_response(&self) -> Option<(f64, f64)> {
        Some((
            self.first(EventKind::StaffArrived)?,
            self.first(EventKind::Resolved)?,
        ))
    }

    /// The sleeping breathing rate at the start (the simulator's truth of the
    /// first ceiling estimate, taken while the resident is still asleep).
    pub fn sleeping_rate_bpm(&self) -> Option<f64> {
        self.breathing
            .iter()
            .find(|b| b.source.starts_with("ceiling"))
            .map(|b| b.truth_bpm as f64)
    }

    /// The resident's true state in one episode frame.
    pub fn frame_state(frame: &WorldFrame) -> Option<PersonState> {
        frame
            .people
            .iter()
            .find(|p| p.id == RESIDENT_ID)
            .map(|p| p.truth_state)
    }
}

/// An episode time (the World's f32 tick) on the day clock, s, as the day
/// file holds it: f32 seconds of the day (timeline::to_contract). Frames,
/// spans, events and breathing all go through this one function, so a
/// breathing sample on a state change's tick falls in that change's span.
/// Tick 9030 is 90.29999542 s; from 7200 s it is 7290.2998047 s on the day
/// clock, not 7290.29999542 s.
pub fn day_t(start_s: f64, t: f32) -> f64 {
    (start_s + t as f64) as f32 as f64
}

/// End of frame `i`: the next frame's time, or the end of the recording.
fn frame_end(frames: &[WorldFrame], i: usize, start_s: f64, duration_s: f64) -> f64 {
    frames
        .get(i + 1)
        .map_or(start_s + duration_s, |n| day_t(start_s, n.t))
}

/// The resident's states, one span per frame, merged. Asleep only before the
/// first change from lying in bed (the episode starts asleep and the resident
/// lies awake after being helped back to bed).
fn resident_spans(
    frames: &[WorldFrame],
    start_s: f64,
    duration_s: f64,
    fp: &FloorPlan,
) -> Vec<Span> {
    let mut out = Vec::with_capacity(frames.len());
    let mut woke = false;
    let mut room = Room::Bedroom;
    for (i, f) in frames.iter().enumerate() {
        let Some(person) = f.people.iter().find(|p| p.id == RESIDENT_ID) else {
            continue;
        };
        let state = person.truth_state;
        woke |= state != PersonState::LyingInBed;
        room = if state == PersonState::InBathroom {
            Room::Bathroom
        } else {
            fp.room_of(person.position).unwrap_or(room)
        };
        let begin = if i == 0 {
            start_s
        } else {
            day_t(start_s, f.t)
        };
        out.push(Span {
            start_s: begin,
            end_s: frame_end(frames, i, start_s, duration_s),
            act: Act {
                state,
                room,
                asleep: !woke,
            },
        });
    }
    compress(out)
}

fn robot_modes(frames: &[WorldFrame], start_s: f64, duration_s: f64) -> Vec<ModeSpan> {
    let mut out: Vec<ModeSpan> = Vec::new();
    for (i, f) in frames.iter().enumerate() {
        let end = frame_end(frames, i, start_s, duration_s);
        match out.last_mut() {
            Some(m) if m.mode == f.robot.mode => m.end_s = end,
            _ => out.push(ModeSpan {
                start_s: if i == 0 {
                    start_s
                } else {
                    day_t(start_s, f.t)
                },
                end_s: end,
                mode: f.robot.mode,
            }),
        }
    }
    out
}

/// Every frame's true state equals the merged day timeline at that frame's
/// day-clock time. Returns the first mismatch.
pub fn mismatch(ep: &Episode, day: &[Span]) -> Option<String> {
    for f in &ep.recording.frames {
        let Some(truth) = Episode::frame_state(f) else {
            return Some(format!("frame at {} s has no {RESIDENT_ID}", f.t));
        };
        let t = day_t(ep.start_s, f.t);
        let got = crate::timeline::at(day, t).act.state;
        if got != truth {
            return Some(format!(
                "at episode t = {:.1} s the day says {got:?}, the episode {truth:?}",
                f.t
            ));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::residents::roster;
    use crate::timeline::{coverage_error, splice, DAY_S};
    use crate::{places::FloorPlan, schedule};

    #[test]
    fn a_breathing_sample_on_a_changes_tick_falls_in_that_changes_span() {
        // The resident wakes on tick 9030 (90.29999542 s) of an episode from 7200 s,
        // and the radar's sample is on the same tick.
        let (start, tick) = (7200.0, 9030f32 * 0.01);
        let act = |asleep| Act { state: PersonState::LyingInBed, room: Room::Bedroom, asleep };
        let edge = day_t(start, tick);
        let spans = [Span { start_s: start, end_s: edge, act: act(true) }, Span { start_s: edge, end_s: start + 1080.0, act: act(false) }];
        // The sample's time as from_recording writes it (f32 seconds of the day).
        let sample = (day_t(start, tick) as f32) as f64;
        assert!(!crate::timeline::at(&spans, sample).act.asleep);
        // The f64 sum the spans used to take is past the f32 time, so the sample read as still asleep.
        assert!(start + tick as f64 > sample);
    }

    /// Apartment 1's recording of a short home night (the resident wakes at
    /// 02:01 and sits on the bed edge with the aid out of reach).
    pub(crate) fn short_night() -> Recording {
        let cfg = vigil_wing::WingConfig { duration_s: 75.0, ..vigil_wing::WingConfig::default() };
        let mut run = vigil_wing::WingSim::new(cfg).run();
        run.apartments.swap_remove(0).0
    }

    /// Resident 1's real day: schedule with the window kept free, episode spliced in.
    #[test]
    fn resident_one_window_equals_the_episode() {
        let fp = FloorPlan::new(&vigil_world::apartment::build());
        let ep = Episode::from_recording(short_night(), &fp);
        assert_eq!(ep.start_s, 7200.0, "the home's night starts at 02:00:00");
        assert_eq!(ep.duration_s, 75.0);
        let p = &roster()[0];
        let sched = schedule::build(p, &fp, Some(ep.reserved()), 1);
        let day = splice(&sched.spans, &ep.spans);
        assert_eq!(mismatch(&ep, &day), None);
        let iv = day.iter().map(|s| (s.start_s, s.end_s));
        assert_eq!(coverage_error(iv, 0.0, DAY_S as f64), None);
        // Asleep into the episode, awake after it: no seam at either edge.
        let before = crate::timeline::at(&day, ep.start_s - 1.0).act;
        let first = crate::timeline::at(&day, ep.start_s).act;
        assert_eq!(before, first, "01:59:59 and 02:00:00 are the same sleep");
        assert!(first.asleep);
        // Events and samples are on the day clock, inside the window.
        assert!(ep.events.iter().all(|e| ep.contains(e.t as f64)));
        assert!(ep.events.iter().all(|e| e.kind != EventKind::StateChanged));
        assert!(ep.breathing.iter().all(|b| ep.contains(b.t as f64)));
        // The bed-edge alert is shifted onto the day clock: episode t + start.
        let raw = ep
            .recording
            .events
            .iter()
            .find(|e| e.kind == EventKind::SittingOnBedEdge)
            .expect("the resident sits on the bed edge by 02:01:15");
        let edge = ep.first(EventKind::SittingOnBedEdge).unwrap();
        assert!(
            (edge - day_t(ep.start_s, raw.t)).abs() < 1e-2 && ep.contains(edge),
            "bed edge at {edge}"
        );
        // Robot modes tile the window.
        let iv = ep.robot.iter().map(|m| (m.start_s, m.end_s));
        assert_eq!(coverage_error(iv, ep.start_s, ep.end_s()), None);
    }
}
