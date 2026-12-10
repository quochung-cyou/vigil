//! What a recording's resident did in the strips an exit zone gained when
//! it came to cover the doorway's reveal, and whether the door rule raises
//! anything different for it (scoring evidence only).
//!
//! The exit zone (vigil-perception `exits`) runs from the door wall's outer
//! face, across the reveal, to 0.5 m in from its inner face. Before, it ran
//! 0.5 m in from the wall's centre line. The gain is two strips, each half
//! the wall's thickness deep over the doorway's width: the reveal's outer
//! half and a band in front of the old zone. Both zones are built from the
//! recording's own layout (its doors and walls), never from constants.
//!
//! For each door out, `measure` counts the resident's frames and seconds in
//! the gained strips (all, and in the care rules' night window). It replays
//! the product's care rules on the recorded truth twice, as the wing's
//! scoring does (`scoring::Reference`), once with each zone set, and lists
//! the door alerts of each. The door rule can only raise at night: "At a
//! door out of the apartment" after `exit_dwell_s` in a zone, and "Left the
//! apartment" when the resident was last seen in a zone. Identical lists
//! mean the gain changed nothing in that recording.

use crate::scoring::Reference;
use vigil_care::door::inside;
use vigil_contract::{Layout, Recording};
use vigil_core::care::EventKind;
use vigil_core::state::PersonState;
use vigil_nodes::msg::CarePlanMsg;
use vigil_perception::{exits, Exit, EXIT_ZONE_DEPTH_M};

/// One care tick of a resident's recorded truth.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    pub t: f32,
    /// Wall-clock seconds after midnight.
    pub clock_s: f32,
    pub state: PersonState,
    /// Where they are in the apartment's frame; None: not in the apartment.
    pub pos: Option<[f32; 2]>,
}

/// The care plan the recording's room node ran, as a simulated room node is
/// provisioned (vigil_world::demo_home::care_plan). Each replay sets the door
/// rule's zones (`measure`).
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub care: CarePlanMsg,
}

/// The time in one door's gained strips.
#[derive(Clone, Debug, PartialEq)]
pub struct StripTime {
    pub door_id: String,
    pub frames: u32,
    pub night_frames: u32,
    pub seconds: f32,
    pub night_seconds: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StripReport {
    pub samples: usize,
    pub per_exit: Vec<StripTime>,
    /// The door alerts (kind, t) with the zone of the rule, and with the zone before.
    pub alerts_now: Vec<(EventKind, f32)>,
    pub alerts_before: Vec<(EventKind, f32)>,
}

impl StripReport {
    pub fn identical(&self) -> bool {
        self.alerts_now == self.alerts_before
    }
}

/// The exit's zone as it was measured before: 0.5 m in from its wall's centre line.
pub fn zone_before(e: &Exit) -> Vec<[f32; 2]> {
    e.strip(0.0, EXIT_ZONE_DEPTH_M)
}

/// The resident's recorded truth, one sample per frame: the first resident
/// of the recording, in the apartment while their pelvis is on a room of
/// the recording's layout (else out of it, as the wing's slot test puts
/// them), at the recording's clock.
pub fn track_of(rec: &Recording) -> Result<Vec<Sample>, String> {
    let id = &rec.residents.first().ok_or_else(|| format!("{}: no resident", rec.meta.id))?.id;
    Ok(rec
        .frames
        .iter()
        .map(|f| {
            let person = f.people.iter().find(|p| &p.id == id);
            let pos = person.map(|p| p.position).filter(|&p| rec.layout.rooms.iter().any(|r| r.contains(p)));
            let state = match (person, pos) {
                (Some(p), Some(_)) => p.truth_state,
                _ => PersonState::OutOfView,
            };
            Sample { t: f.t, clock_s: rec.meta.start_clock_s + f.t, state, pos }
        })
        .collect())
}

/// The plan the recording's room node ran: its resident's as a simulated room
/// node is provisioned (the demo home's, with the resident's walking aid)
/// and, for a home run's apartment, the bathroom check and wander risk it
/// recorded (`meta.apartment`).
pub fn plan_of(rec: &Recording) -> Result<Plan, String> {
    let r = rec.residents.first().ok_or("the recording names no resident")?;
    let care = vigil_world::demo_home::care_plan(&r.id, r.uses_walking_aid, &vigil_world::apartment::build())?;
    Ok(Plan {
        care: match &rec.meta.apartment {
            Some(a) => CarePlanMsg { long_bathroom_s: a.long_bathroom_s, wander_risk: a.wander_risk, ..care },
            None => care,
        },
    })
}

/// The strip counts and both alert lists for `track` in `layout`, each
/// sample `dt_s` long.
pub fn measure(layout: &Layout, plan: &Plan, dt_s: f32, track: &[Sample]) -> Result<StripReport, String> {
    let exits = exits(layout)?;
    let now: Vec<Vec<[f32; 2]>> = exits.iter().map(|e| e.zone.polygon.clone()).collect();
    let before: Vec<Vec<[f32; 2]>> = exits.iter().map(zone_before).collect();
    let cfg = plan.care.config();
    let night = |clock_s: f32| cfg.is_night(clock_s);
    let per_exit = exits
        .iter()
        .zip(now.iter().zip(&before))
        .map(|(e, (z, b))| {
            let (mut frames, mut night_frames) = (0u32, 0u32);
            for s in track.iter().filter(|s| s.pos.is_some_and(|p| inside(p, z) && !inside(p, b))) {
                frames += 1;
                night_frames += u32::from(night(s.clock_s));
            }
            StripTime { door_id: e.zone.id.clone(), frames, night_frames, seconds: frames as f32 * dt_s, night_seconds: night_frames as f32 * dt_s }
        })
        .collect();
    let replay = |zones: &[Vec<[f32; 2]>]| {
        let mut r = Reference::new(&CarePlanMsg { exit_zones: zones.to_vec(), ..plan.care.clone() });
        for s in track {
            r.observe(s.t, s.clock_s, s.state, 0.3, s.pos);
        }
        r.alerts.iter().filter(|a| matches!(a.kind, EventKind::AtApartmentDoor | EventKind::LeftApartment)).map(|a| (a.kind, a.t)).collect()
    };
    Ok(StripReport { samples: track.len(), per_exit, alerts_now: replay(&now), alerts_before: replay(&before) })
}

/// The self-test (`vigil_exit_strips --check`), on today's apartment
/// (vigil-world `apartment::build`) and synthetic tracks at 10 Hz, 02:00:
/// - 12 s standing in the band the zone gained in front of the entry door
///   (x 7.97): 120 frames there, all at night; the door alert with the
///   zone of the rule only;
/// - walking out of view from that band: "Left the apartment" with the
///   zone of the rule only;
/// - the same 12 s by day: the frames counted, no alert with either zone;
/// - 12 s in the old zone's middle: no frame in the strips, the same alert
///   with both zones.
pub fn self_check() -> Result<(), String> {
    let layout = vigil_world::apartment::build().layout;
    // Resident 1's plan as provisioned, with a wander risk, no walking aid, bathroom after 20 min.
    let care = vigil_world::demo_home::care_plan("resident-1", false, &vigil_world::apartment::build())?;
    let plan = Plan { care: CarePlanMsg { long_bathroom_s: 1200.0, wander_risk: true, ..care } };
    let at = |pos: Option<[f32; 2]>, state: PersonState, clock0: f32, n: usize, t0: f32| -> Vec<Sample> {
        (0..n).map(|k| {
            let t = t0 + k as f32 * 0.1;
            Sample { t, clock_s: clock0 + t, state, pos }
        }).collect()
    };
    let ensure = |ok: bool, what: &str| if ok { Ok(()) } else { Err(format!("self-check: {what}")) };
    let kinds = |v: &[(EventKind, f32)]| v.iter().map(|a| a.0).collect::<Vec<_>>();
    // The entry door's strip time, and every other exit's (the patio door's).
    let entry = |r: &StripReport| r.per_exit.iter().find(|s| s.door_id == vigil_world::apartment::ENTRY_DOOR_ID).cloned();
    let others = |r: &StripReport| r.per_exit.iter().filter(|s| s.door_id != vigil_world::apartment::ENTRY_DOOR_ID).map(|s| s.frames).sum::<u32>();
    let band = Some([7.97, 1.1]);
    // Standing in the gained band at night.
    let r = measure(&layout, &plan, 0.1, &at(band, PersonState::Standing, 7200.0, 120, 0.0))?;
    let e = entry(&r).ok_or_else(|| "self-check: the layout has no entry door".to_string())?;
    ensure(e.frames == 120 && e.night_frames == 120 && others(&r) == 0, "120 night frames in the entry's gained band, none at the other exits")?;
    ensure((e.seconds - 12.0).abs() < 1e-3, "12 s in the band")?;
    ensure(kinds(&r.alerts_now) == [EventKind::AtApartmentDoor] && r.alerts_before.is_empty(), "the dwell alert with the rule's zone only")?;
    // Out of view from the band.
    let mut out = at(band, PersonState::Walking, 7200.0, 20, 0.0);
    out.extend(at(None, PersonState::OutOfView, 7200.0, 20, 2.0));
    let r = measure(&layout, &plan, 0.1, &out)?;
    ensure(kinds(&r.alerts_now) == [EventKind::LeftApartment] && r.alerts_before.is_empty(), "leaving from the band with the rule's zone only")?;
    // By day.
    let r = measure(&layout, &plan, 0.1, &at(band, PersonState::Standing, 12.0 * 3600.0, 120, 0.0))?;
    let e = entry(&r).ok_or_else(|| "self-check: the layout has no entry door".to_string())?;
    ensure(e.frames == 120 && e.night_frames == 0 && r.identical() && r.alerts_now.is_empty(), "by day the band raises nothing")?;
    // In the old zone's middle.
    let r = measure(&layout, &plan, 0.1, &at(Some([8.25, 1.1]), PersonState::Standing, 7200.0, 120, 0.0))?;
    let e = entry(&r).ok_or_else(|| "self-check: the layout has no entry door".to_string())?;
    ensure(e.frames == 0 && r.identical() && kinds(&r.alerts_now) == [EventKind::AtApartmentDoor], "both zones raise the old zone's alert")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_self_check_passes() {
        super::self_check().unwrap();
    }
}
