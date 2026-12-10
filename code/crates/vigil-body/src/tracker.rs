//! The one pose function: the simulator's people, over time, become the
//! `BodyPose` recorded in every frame and drawn by every consumer.
//!
//! Per person (as the website's figure did it before poses were recorded):
//! - the character is fixed by id and role (`rig::character_for`);
//! - the state's clip (`rig::clip_for`) cross-fades in over `CROSSFADE_S`
//!   while the previous one fades out; a person who appears (or reappears)
//!   starts in their clip without a fade;
//! - a walk cycle advances with the ground speed (smoothed over
//!   `SPEED_TAU_S`) over the clip's natural speed, so the feet keep pace with
//!   the floor, capped at `MAX_WALK_TIME_SCALE`; its recorded time is not
//!   wrapped (it only grows, so frames interpolate linearly) and every
//!   evaluator wraps it into the clip's key span (`clip::clip_time`);
//! - the heading follows the simulator's yaw at `TURN_RATE`;
//! - the chest bone carries the breathing excursion;
//! - contacts the clips do not know (feet on the floor when seated, hands
//!   on the walker grips) are solved by `ik` and recorded as overrides.

use crate::clip::key_span;
use crate::ik::{self, Contacts};
use crate::library::{library, Library};
use crate::rig::{
    character_for, damp_angle, is_walk, smooth_speed, CharacterId, Lod, CROSSFADE_S, JUMP_MPS,
    MAX_WALK_TIME_SCALE, SPEED_TAU_S, TURN_RATE,
};
use std::collections::BTreeMap;
use vigil_contract::{BodyPose, ClipLayer, PersonFrame};

#[derive(Clone, Debug)]
#[cfg_attr(feature = "checkpoint", derive(serde::Serialize, serde::Deserialize))]
struct Fade {
    from: f32,
    to: f32,
    elapsed: f32,
}

#[derive(Clone, Debug)]
struct TrackLayer {
    clip: &'static str,
    time: f32,
    weight: f32,
    fade: Option<Fade>,
}

#[derive(Clone, Debug)]
struct Track {
    character: CharacterId,
    layers: Vec<TrackLayer>,
    current: &'static str,
    yaw: f32,
    speed: f32,
    last_pos: [f32; 2],
    /// Stature over the character's built height (`stature`).
    scale: f32,
}

/// Pose state of everyone in one world run.
#[derive(Clone, Debug, Default)]
pub struct PoseTracker {
    tracks: BTreeMap<String, Track>,
    /// The body of every person present at `last_t`.
    bodies: BTreeMap<String, BodyPose>,
    last_t: Option<f32>,
}

/// A person's figure scale: their stature (published percentiles, `stature`)
/// over the character's built height.
pub fn stature_scale(lib: &Library, c: CharacterId, id: &str) -> f32 {
    crate::stature::stature_of(id, c) / lib.figure(c, Lod::Lod0).height_m
}

/// Clip time range (first and last key) of a clip in a character.
fn span(lib: &Library, c: CharacterId, clip: &str) -> (f32, f32) {
    key_span(lib.figure(c, Lod::Lod0).asset.clip(clip).expect("every clip in every character"))
}

/// Everything a `PoseTracker` has become, for the simulator's checkpoint. A
/// clip is carried by its name and taken back from `rig::CLIPS`, the clips
/// every character file holds. Feature `checkpoint` only (vigil-world turns
/// it on): no other build of this crate has the state or its encoding.
#[cfg(feature = "checkpoint")]
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct PoseTrackerState {
    tracks: Vec<(String, TrackState)>,
    // A contract type, which leaves fields out by default: into a checkpoint as JSON.
    #[serde(with = "vigil_contract::checkpoint_json")]
    bodies: BTreeMap<String, BodyPose>,
    last_t: Option<f32>,
}

#[cfg(feature = "checkpoint")]
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
struct TrackState {
    character: CharacterId,
    layers: Vec<(String, f32, f32, Option<Fade>)>,
    current: String,
    yaw: f32,
    speed: f32,
    last_pos: [f32; 2],
    scale: f32,
}

#[cfg(feature = "checkpoint")]
fn clip_named(name: &str) -> Result<&'static str, String> {
    crate::rig::CLIPS.iter().find(|c| **c == name).copied().ok_or_else(|| format!("pose tracker: no clip {name:?}"))
}

impl PoseTracker {
    #[cfg(feature = "checkpoint")]
    pub fn state(&self) -> PoseTrackerState {
        let PoseTracker { tracks, bodies, last_t } = self;
        let tracks = tracks
            .iter()
            .map(|(id, t)| {
                let Track { character, layers, current, yaw, speed, last_pos, scale } = t;
                let layers = layers
                    .iter()
                    .map(|l| {
                        let TrackLayer { clip, time, weight, fade } = l;
                        (clip.to_string(), *time, *weight, fade.clone())
                    })
                    .collect();
                let s = TrackState {
                    character: *character,
                    layers,
                    current: current.to_string(),
                    yaw: *yaw,
                    speed: *speed,
                    last_pos: *last_pos,
                    scale: *scale,
                };
                (id.clone(), s)
            })
            .collect();
        PoseTrackerState { tracks, bodies: bodies.clone(), last_t: *last_t }
    }

    #[cfg(feature = "checkpoint")]
    pub fn from_state(s: PoseTrackerState) -> Result<Self, String> {
        let PoseTrackerState { tracks, bodies, last_t } = s;
        let mut out = BTreeMap::new();
        for (id, t) in tracks {
            let TrackState { character, layers, current, yaw, speed, last_pos, scale } = t;
            let layers = layers
                .into_iter()
                .map(|(clip, time, weight, fade)| Ok(TrackLayer { clip: clip_named(&clip)?, time, weight, fade }))
                .collect::<Result<_, String>>()?;
            out.insert(id, Track { character, layers, current: clip_named(&current)?, yaw, speed, last_pos, scale });
        }
        Ok(PoseTracker { tracks: out, bodies, last_t })
    }

    pub fn new() -> Self {
        Self::default()
    }

    /// Advance to time `t` (s) with the people present now and write each
    /// person's body into their frame. Calling it twice at the same
    /// time changes nothing; going back in time starts every pose afresh.
    pub fn track(&mut self, t: f32, people: &mut [PersonFrame]) {
        self.track_with(library(), t, people, |_| Contacts::default());
    }

    /// `track`, with each person's contacts (the walker grips while they push it).
    pub fn track_contacts(&mut self, t: f32, people: &mut [PersonFrame], contacts: impl Fn(&PersonFrame) -> Contacts) {
        self.track_with(library(), t, people, contacts);
    }

    pub fn track_with(&mut self, lib: &Library, t: f32, people: &mut [PersonFrame], contacts: impl Fn(&PersonFrame) -> Contacts) {
        self.advance_with(lib, t, people, contacts);
        self.dress(people);
    }

    /// Advance to time `t` with the people present now (the bodies are kept
    /// for `dress`). Idempotent at one time, so a world loop may call it from
    /// each step that needs the bodies of time `t`.
    pub fn advance(&mut self, t: f32, people: &[PersonFrame], contacts: impl Fn(&PersonFrame) -> Contacts) {
        self.advance_with(library(), t, people, contacts);
    }

    /// Write the bodies of the last `advance` into `people` (none for people
    /// not present then).
    pub fn dress(&self, people: &mut [PersonFrame]) {
        for p in people.iter_mut() {
            p.body = self.bodies.get(&p.id).cloned();
        }
    }

    /// A copy of `people` with their bodies.
    pub fn dressed(&self, people: &[PersonFrame]) -> Vec<PersonFrame> {
        let mut out = people.to_vec();
        self.dress(&mut out);
        out
    }

    pub fn advance_with(&mut self, lib: &Library, t: f32, people: &[PersonFrame], contacts: impl Fn(&PersonFrame) -> Contacts) {
        let dt = match self.last_t {
            Some(prev) if t >= prev => t - prev,
            Some(_) => {
                self.tracks.clear();
                0.0
            }
            None => 0.0,
        };
        self.last_t = Some(t);
        // People absent now start afresh when they are next present.
        self.tracks.retain(|id, _| people.iter().any(|p| &p.id == id));
        self.bodies.clear();
        for p in people.iter() {
            let clip = crate::rig::clip_for_person(p);
            let track = self.tracks.entry(p.id.clone()).or_insert_with(|| {
                let character = character_for(&p.id, p.role);
                Track {
                    character,
                    layers: vec![TrackLayer {
                        clip,
                        time: span(lib, character, clip).0,
                        weight: 1.0,
                        fade: None,
                    }],
                    current: clip,
                    yaw: p.yaw_rad,
                    speed: 0.0,
                    last_pos: p.position,
                    scale: stature_scale(lib, character, &p.id),
                }
            });
            if dt > 0.0 {
                let d = ((p.position[0] - track.last_pos[0]).powi(2) + (p.position[1] - track.last_pos[1]).powi(2)).sqrt();
                track.speed = smooth_speed(track.speed, d / dt, dt, SPEED_TAU_S, JUMP_MPS);
                track.yaw = damp_angle(track.yaw, p.yaw_rad, TURN_RATE, dt);
            }
            track.last_pos = p.position;
            if clip != track.current {
                // The current clip fades out from its weight now; the new one
                // restarts and fades in (three.js crossFadeFrom).
                for l in track.layers.iter_mut().filter(|l| l.clip == track.current) {
                    l.fade = Some(Fade {
                        from: l.weight,
                        to: 0.0,
                        elapsed: 0.0,
                    });
                }
                track.layers.retain(|l| l.clip != clip);
                track.layers.push(TrackLayer {
                    clip,
                    time: span(lib, track.character, clip).0,
                    weight: 0.0,
                    fade: Some(Fade {
                        from: 0.0,
                        to: 1.0,
                        elapsed: 0.0,
                    }),
                });
                track.current = clip;
            }
            let fig = lib.figure(track.character, Lod::Lod0);
            for l in track.layers.iter_mut() {
                if is_walk(l.clip) {
                    // Stride scales with stature.
                    let natural = fig.natural_speed[l.clip] * track.scale;
                    let scale = (track.speed / natural).clamp(0.0, MAX_WALK_TIME_SCALE);
                    l.time += dt * scale;
                }
                if let Some(f) = l.fade.as_mut() {
                    f.elapsed += dt;
                    let u = (f.elapsed / CROSSFADE_S).min(1.0);
                    l.weight = f.from + (f.to - f.from) * u;
                    if u >= 1.0 {
                        l.fade = None;
                    }
                }
            }
            track.layers.retain(|l| l.weight > 0.0 || l.fade.is_some());
            let mut body = BodyPose {
                character: track.character.name().to_string(),
                yaw_rad: track.yaw,
                layers: track
                    .layers
                    .iter()
                    .filter(|l| l.weight > 0.0)
                    .map(|l| ClipLayer {
                        clip: l.clip.to_string(),
                        time_s: l.time,
                        weight: l.weight,
                    })
                    .collect(),
                overrides: Vec::new(),
                breath_chest_m: p.breath_m,
                breath_abdomen_m: p.breath_abdomen_m,
                scale: track.scale,
            };
            body.overrides = ik::solve(lib, p, &body, &contacts(p));
            self.bodies.insert(p.id.clone(), body);
        }
    }
}

/// The body of a single frame with no history (a dataset sample): the
/// person's character and state clip at full weight, facing their yaw, a
/// walk cycle at `phase` (0..1) of its stride.
pub fn still(p: &PersonFrame, phase: f32) -> BodyPose {
    still_with(library(), p, phase, &Contacts::default())
}

/// `still`, with the person's contacts (the walker grips while they push it).
pub fn still_contacts(p: &PersonFrame, phase: f32, contacts: &Contacts) -> BodyPose {
    still_with(library(), p, phase, contacts)
}

pub fn still_with(lib: &Library, p: &PersonFrame, phase: f32, contacts: &Contacts) -> BodyPose {
    let character = character_for(&p.id, p.role);
    let clip = crate::rig::clip_for_person(p);
    let (lo, hi) = span(lib, character, clip);
    let time = if is_walk(clip) { lo + phase.rem_euclid(1.0) * (hi - lo) } else { lo };
    let mut body = BodyPose {
        character: character.name().to_string(),
        yaw_rad: p.yaw_rad,
        layers: vec![ClipLayer {
            clip: clip.to_string(),
            time_s: time,
            weight: 1.0,
        }],
        overrides: Vec::new(),
        breath_chest_m: p.breath_m,
        breath_abdomen_m: p.breath_abdomen_m,
        scale: stature_scale(lib, character, &p.id),
    };
    body.overrides = ik::solve(lib, p, &body, contacts);
    body
}

/// The body to draw for `p`: its recorded pose, or the still pose of its state.
pub fn body_of(p: &PersonFrame) -> BodyPose {
    p.body.clone().unwrap_or_else(|| still(p, 0.0))
}
