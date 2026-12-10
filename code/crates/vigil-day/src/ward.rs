//! The Rosewood wing: eight one-resident rooms. Every room is a copy of the
//! apartment design in `vigil_world::apartment::build()` (bedroom, en-suite
//! bathroom, living/dining room); the website shows that one layout in 3D.

use crate::residents::Profile;
use vigil_contract::WardRoom;

pub const WARD_NAME: &str = "Rosewood wing";

pub fn rooms(roster: &[Profile]) -> Vec<WardRoom> {
    roster
        .iter()
        .map(|p| WardRoom {
            id: p.room_id(),
            name: format!("Room {}", p.number),
            resident_ids: vec![p.id()],
        })
        .collect()
}
