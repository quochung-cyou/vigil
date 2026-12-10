//! How near a carer was to the resident while she was on the floor, from a
//! world recording's truth (scoring only: the product never sees it). At every
//! recorded frame in which the resident is truly on the floor (lying or
//! sitting, as `standoff` picks its floor frames), the nearest carer
//! (`Role::Staff`; a visitor is not one) and their distance from her, pelvis to
//! pelvis on the floor plan, with the carer's own true state. `vigil_hil
//! carer-distance` prints how many of those frames had a carer within given
//! radii: the night `standoff::SEEN_WITHIN_M` is set against.

use serde::Serialize;
use vigil_contract::Recording;
use vigil_core::state::{PersonState, Role};

/// One recorded frame with the resident on the floor.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FloorFrame {
    pub t: f32,
    pub resident_state: PersonState,
    /// The nearest carer in the frame, their true state and distance from
    /// the resident, m; None when no carer is in the frame.
    pub carer: Option<String>,
    pub carer_state: Option<PersonState>,
    pub nearest_m: Option<f32>,
}

impl FloorFrame {
    /// A carer within `r` m of the resident (at `r` counts).
    pub fn within(&self, r: f32) -> bool {
        self.nearest_m.is_some_and(|d| d <= r)
    }
}

/// A recording's floor frames.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CarerDistance {
    pub recording: String,
    pub resident: String,
    pub frames: Vec<FloorFrame>,
}

impl CarerDistance {
    /// Floor frames with a carer within `r` m of the resident (at `r` counts).
    pub fn within(&self, r: f32) -> usize {
        self.frames.iter().filter(|f| f.within(r)).count()
    }

    /// Floor frames with a carer in them.
    pub fn with_carer(&self) -> usize {
        self.frames.iter().filter(|f| f.carer.is_some()).count()
    }
}

/// Whether a true state is on the floor (`standoff`'s floor frames).
pub fn on_floor(s: PersonState) -> bool {
    matches!(s, PersonState::LyingOnFloor | PersonState::SittingOnFloor)
}

/// The floor frames of `rec`, an apartment's recording: its one resident's.
pub fn floor_frames(rec: &Recording) -> Result<CarerDistance, String> {
    let resident = match &rec.residents[..] {
        [r] => r.id.clone(),
        rs => return Err(format!("{}: {} residents, not one", rec.meta.id, rs.len())),
    };
    let frames = rec
        .frames
        .iter()
        .filter_map(|f| {
            let her = f.people.iter().find(|p| p.id == resident).filter(|p| on_floor(p.truth_state))?;
            let d = |p: &&vigil_contract::PersonFrame| (p.position[0] - her.position[0]).hypot(p.position[1] - her.position[1]);
            let carer = f.people.iter().filter(|p| p.role == Role::Staff).min_by(|a, b| d(a).total_cmp(&d(b)));
            Some(FloorFrame {
                t: f.t,
                resident_state: her.truth_state,
                carer: carer.map(|c| c.id.clone()),
                carer_state: carer.map(|c| c.truth_state),
                nearest_m: carer.map(|c| d(&c)),
            })
        })
        .collect();
    Ok(CarerDistance { recording: rec.meta.id.clone(), resident, frames })
}

#[cfg(test)]
mod tests {
    use super::*;
    use vigil_contract::{fixtures, PersonFrame};
    use PersonState::*;

    /// The committed apartment night, its frames replaced: at each `t` the
    /// resident at (1, 1) in her state, and the others given (role, position,
    /// state), each made from the fixture's resident.
    fn night(frames: &[(f32, PersonState, &[(Role, [f32; 2], PersonState)])]) -> Recording {
        let mut rec = fixtures::read_recording(&fixtures::path(env!("CARGO_MANIFEST_DIR"), fixtures::APARTMENT_NIGHT)).unwrap();
        let template = rec.frames[0].clone();
        let her = template.people.iter().find(|p| p.id == rec.residents[0].id).expect("the fixture's resident").clone();
        let person = |id: String, role, position, truth_state| PersonFrame { id, role, position, truth_state, ..her.clone() };
        rec.frames = frames
            .iter()
            .map(|&(t, state, others)| {
                let mut f = template.clone();
                f.t = t;
                f.people = vec![person(her.id.clone(), Role::Resident, [1.0, 1.0], state)];
                f.people.extend(others.iter().enumerate().map(|(k, &(role, at, s))| person(format!("other-{k}"), role, at, s)));
                f
            })
            .collect();
        rec
    }

    /// Distances exact in f32: 0.5, 1.0, 1.25 and 2.5 m from (1, 1).
    #[test]
    fn the_nearest_carer_is_counted_on_the_floor_frames_only() {
        let rec = night(&[
            (0.0, Standing, &[(Role::Staff, [1.0, 1.5], Standing)]),
            (0.1, LyingOnFloor, &[]),
            (0.2, LyingOnFloor, &[(Role::Staff, [2.5, 3.0], Walking)]),
            (0.3, LyingOnFloor, &[(Role::Staff, [2.5, 3.0], Standing), (Role::Staff, [1.75, 2.0], Kneeling), (Role::Visitor, [1.0, 1.5], Standing)]),
            (0.4, SittingOnFloor, &[(Role::Staff, [2.0, 1.0], Walking)]),
            (0.5, Kneeling, &[(Role::Staff, [1.0, 1.5], Kneeling)]),
        ]);
        let c = floor_frames(&rec).unwrap();
        assert_eq!(c.resident, rec.residents[0].id);
        assert_eq!(c.frames.iter().map(|f| f.t).collect::<Vec<_>>(), [0.1, 0.2, 0.3, 0.4]);
        assert_eq!(c.frames.iter().map(|f| f.nearest_m).collect::<Vec<_>>(), [None, Some(2.5), Some(1.25), Some(1.0)]);
        assert_eq!(c.frames.iter().map(|f| f.carer_state).collect::<Vec<_>>(), [None, Some(Walking), Some(Kneeling), Some(Walking)]);
        assert_eq!((c.frames[2].carer.as_deref(), c.frames[3].resident_state), (Some("other-1"), SittingOnFloor));
        assert_eq!(c.with_carer(), 3);
        assert_eq!([2.5, 1.4, 1.25, 1.0, 0.99].map(|r| c.within(r)), [3, 2, 2, 1, 0]);    }

    #[test]
    fn an_apartment_recording_has_one_resident() {
        let mut rec = night(&[(0.0, LyingOnFloor, &[])]);
        let one = rec.residents[0].clone();
        rec.residents.push(one);
        assert!(floor_frames(&rec).unwrap_err().contains("2 residents"));
        rec.residents.clear();
        assert!(floor_frames(&rec).unwrap_err().contains("0 residents"));
    }
}
