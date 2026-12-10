//! Every seat's spot lies in the seat's own room, in every apartment of the
//! wing (engineering review, 2026-11-19, with DINING-2's layout row). The spot is
//! where a seat is walked to and where the robot drives to for it (vigil-day
//! `FloorPlan::spot`). vigil-day takes it only from approach points in the
//! seat's own room (DINING-2a); this holds the layout to that: a later move
//! that leaves a seat no spot in its room fails here, or in `FloorPlan::new`.
//!
//! Run with `--nocapture` for the `SEAT-SPOT` lines: each apartment's seats,
//! the spot in the wing's frame, its room, and how far the spot is from the
//! approach point it was taken for (`FloorPlan::seat_moved`). Their digest
//! compares two commits' seat spots.

use vigil_day::grid_search::inside;
use vigil_day::places::FloorPlan;

#[test]
fn every_seats_spot_is_in_its_own_room_in_every_apartment_of_the_wing() {
    let w = vigil_wing::layout::build();
    let fp = FloorPlan::new(&w.apartment);
    let mut checked = 0;
    for s in &w.slots {
        for &(place, id, moved) in fp.seat_moved() {
            let spot = s.placement.to_wing(fp.spot(place));
            let room_id = format!("{}/{}", s.id, place.room().id());
            let room = w.layout.rooms.iter().find(|r| r.id == room_id).unwrap_or_else(|| panic!("the wing has no room {room_id}"));
            let in_it = inside(&room.polygon, spot);
            println!("SEAT-SPOT {} {place:?} {id}: spot ({:.4}, {:.4}) in {room_id}: {in_it}; {moved:.4} m from its approach point", s.id, spot[0], spot[1]);
            assert!(in_it, "{} {place:?} ({id}): its spot ({:.3}, {:.3}) is not in {room_id}", s.id, spot[0], spot[1]);
            checked += 1;
        }
    }
    assert_eq!(checked, 3 * w.slots.len(), "the armchair, the sofa and the dining chair in each of {} apartments", w.slots.len());
}
