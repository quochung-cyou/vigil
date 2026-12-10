//! "No step-downs in robot zones confirmed" (`DataCategory::StepDownsConfirmed`,
//! docs/CLOUD.md, ledger N-31). The robot's cliff stop does not reliably
//! detect its 30 mm / 45° design drop, so until a fix passes the robot does
//! not operate where a step-down exists. Per apartment, the installer
//! checks on site, against the confirmed map version, that no room the robot
//! drives has a step-down (stairs, a sunken floor, a shower step) and that
//! every threshold on its routes is removed.
//!
//! The rooms the robot drives are the rooms of that version's document:
//! `SiteMap.rooms[].id` for a robot's map, `Layout.rooms[].id` for a floor
//! plan. Every one is ticked or the value is refused. A room with a step-down
//! cannot be ticked, so its apartment cannot go live with the robot: there is
//! no keep-out zone to fence a drop off yet (it comes with N-32's
//! enforcement on the robot). A newer confirmed version reopens the item
//! (`commissioning::reopen`), and the apartment is blocked until the item is
//! signed off (`required_for_live`).

use crate::db::Tx;
use crate::error::{ApiError, ApiResult};
use crate::views::{name, AptRow, Org};
use serde::Deserialize;
use std::collections::HashMap;
use uuid::Uuid;
use vigil_contract::*;

/// Why a room with a step-down cannot be ticked, in the refusal and on the page.
pub const NO_ROBOT_WITH_A_STEP_DOWN: &str =
    "the robot cannot go live in an apartment with a step-down in a room it drives (ledger N-31)";

/// A room of a map version's document, as the record names it.
#[derive(Clone, Debug, PartialEq)]
pub struct RoomRef {
    pub id: String,
    pub label: String,
}

#[derive(Deserialize)]
struct DocRooms {
    rooms: Vec<DocRoom>,
}

#[derive(Deserialize)]
struct DocRoom {
    id: String,
    /// A floor plan's rooms have a name; a robot's map has none.
    #[serde(default)]
    name: Option<String>,
    /// A floor plan's kind; a robot's map's inferred kind, `None` until named.
    #[serde(default)]
    kind: Option<RoomKind>,
}

/// The rooms of a map version's document, in document order: the rooms the
/// robot drives. Only the rooms are read; the document is the one stored.
pub fn rooms(format: &str, document: &str) -> ApiResult<Vec<RoomRef>> {
    if format != SITE_MAP_FORMAT && format != FLOOR_PLAN_FORMAT {
        return Err(ApiError::internal(format!("map format {format:?} has no rooms the cloud reads")));
    }
    let doc: DocRooms = serde_json::from_str(document).map_err(|e| ApiError::internal(format!("map document rooms: {e}")))?;
    Ok(doc
        .rooms
        .into_iter()
        .map(|r| {
            let label = r
                .name
                .filter(|n| !n.trim().is_empty())
                .or_else(|| r.kind.map(|k| crate::device::words(&name(&k))))
                .unwrap_or_else(|| r.id.clone());
            RoomRef { id: r.id, label }
        })
        .collect())
}

/// What a stored value must hold whatever the map (`commissioning::validate`).
pub fn validate(v: &StepDownsConfirmedValue) -> ApiResult<()> {
    let by = v.checked_by.trim();
    if by.is_empty() || by.chars().count() > 80 {
        return Err(ApiError::bad_request("name who checked the rooms on site (1-80 characters)"));
    }
    if v.rooms.is_empty() {
        return Err(ApiError::bad_request("list every room of the confirmed map, each checked for step-downs"));
    }
    let stepped: Vec<&str> = v.rooms.iter().filter(|r| !r.no_step_down).map(|r| r.room_id.as_str()).collect();
    if !stepped.is_empty() {
        return Err(ApiError::bad_request(format!(
            "a step-down in {}: {NO_ROBOT_WITH_A_STEP_DOWN}",
            stepped.join(", ")
        )));
    }
    if !v.thresholds_removed {
        return Err(ApiError::bad_request(
            "remove every threshold on the robot's routes first (no ramps; a speed cap is not the safeguard): ledger N-31",
        ));
    }
    Ok(())
}

/// `v` checked against the rooms of its map version: exactly every room,
/// none twice, none unknown, every one without a step-down. Returned in
/// document order, as stored.
pub fn canonical(v: StepDownsConfirmedValue, rooms: &[RoomRef]) -> ApiResult<StepDownsConfirmedValue> {
    let mut given: Vec<&str> = Vec::new();
    for r in &v.rooms {
        let id = r.room_id.trim();
        if !rooms.iter().any(|x| x.id == id) {
            return Err(ApiError::bad_request(format!("room {id} is not a room of map v{}", v.version)));
        }
        if given.contains(&id) {
            return Err(ApiError::bad_request(format!("room {id} is listed twice")));
        }
        given.push(id);
    }
    let missing: Vec<String> = rooms.iter().filter(|r| !given.contains(&r.id.as_str())).map(|r| format!("{} ({})", r.label, r.id)).collect();
    if !missing.is_empty() {
        return Err(ApiError::bad_request(format!(
            "every room of map v{} the robot drives is checked; missing: {}",
            v.version,
            missing.join(", ")
        )));
    }
    let out = StepDownsConfirmedValue {
        rooms: rooms
            .iter()
            .map(|r| RoomStepCheck {
                room_id: r.id.clone(),
                no_step_down: v.rooms.iter().any(|x| x.room_id.trim() == r.id && x.no_step_down),
            })
            .collect(),
        checked_by: v.checked_by.trim().to_string(),
        ..v
    };
    validate(&out)?;
    Ok(out)
}

/// A submitted value for apartment `scope` of `site`, checked against the
/// apartment's confirmed map and returned as it is stored ([`canonical`]).
pub async fn checked(tx: &mut Tx, site: Uuid, scope: &str, value: serde_json::Value) -> ApiResult<serde_json::Value> {
    let v: StepDownsConfirmedValue =
        serde_json::from_value(value).map_err(|e| ApiError::bad_request(format!("step-downs confirmed: {e}")))?;
    let map = crate::commissioning::confirmed_map(tx, site, scope, &v.map_id, v.version, "its rooms are checked for step-downs").await?;
    let rooms = rooms(&map.format, &map.document)?;
    let v = StepDownsConfirmedValue { map_id: map.id.to_string(), ..v };
    Ok(serde_json::to_value(canonical(v, &rooms)?)?)
}

/// The rooms of every confirmed map version, by map id (`rooms`), for the
/// commissioning record.
pub async fn confirmed_rooms(tx: &mut Tx) -> ApiResult<HashMap<Uuid, Vec<RoomRef>>> {
    let maps: Vec<(Uuid, String, String)> =
        sqlx::query_as("select id, format, document from site_maps where status = 'Confirmed'").fetch_all(&mut **tx).await?;
    maps.into_iter().map(|(id, format, document)| Ok((id, rooms(&format, &document)?))).collect()
}

/// Apartment `apt`'s rooms on its commissioning record. `rooms`: from
/// [`confirmed_rooms`].
pub fn view(org: &Org, apt: &AptRow, rooms: &HashMap<Uuid, Vec<RoomRef>>) -> ApartmentStepDowns {
    let scope = apt.id.to_string();
    let Some(m) = org.confirmed_map(apt.id) else {
        return ApartmentStepDowns {
            apartment_id: scope,
            map_id: None,
            version: None,
            status: ItemStatus::Missing,
            rooms: Vec::new(),
            thresholds_removed: false,
        };
    };
    let (value, status) = org.version_item::<StepDownsConfirmedValue>(apt.id, DataCategory::StepDownsConfirmed, m);
    let checked = |id: &str| value.as_ref().is_some_and(|v| v.rooms.iter().any(|r| r.room_id == id && r.no_step_down));
    ApartmentStepDowns {
        apartment_id: scope,
        map_id: Some(m.id.to_string()),
        version: Some(m.version as u32),
        status,
        rooms: rooms
            .get(&m.id)
            .map(|rs| {
                rs.iter()
                    .map(|r| StepDownRoomView {
                        room_id: r.id.clone(),
                        label: r.label.clone(),
                        watch: if status == ItemStatus::SignedOff && checked(&r.id) { ExitWatch::Confirmed } else { ExitWatch::Unwatched },
                    })
                    .collect()
            })
            .unwrap_or_default(),
        thresholds_removed: value.as_ref().is_some_and(|v| v.thresholds_removed),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room(id: &str, label: &str) -> RoomRef {
        RoomRef { id: id.into(), label: label.into() }
    }

    fn value(rooms: &[(&str, bool)], thresholds: bool) -> StepDownsConfirmedValue {
        StepDownsConfirmedValue {
            map_id: Uuid::from_u128(1).to_string(),
            version: 2,
            rooms: rooms.iter().map(|&(id, ok)| RoomStepCheck { room_id: id.into(), no_step_down: ok }).collect(),
            thresholds_removed: thresholds,
            checked_by: " Installer A. Berg ".into(),
        }
    }

    #[test]
    fn every_room_the_robot_drives_is_checked_and_none_has_a_step_down() {
        let rooms = [room("r-bed", "Bedroom"), room("r-bath", "Bathroom")];
        let ok = canonical(value(&[("r-bath", true), ("r-bed", true)], true), &rooms).unwrap();
        assert_eq!(ok.rooms.iter().map(|r| r.room_id.as_str()).collect::<Vec<_>>(), ["r-bed", "r-bath"], "in document order");
        assert_eq!(ok.checked_by, "Installer A. Berg");
        let refused = |v: StepDownsConfirmedValue| canonical(v, &rooms).unwrap_err().message;
        assert!(refused(value(&[("r-bed", true)], true)).contains("missing: Bathroom (r-bath)"));
        assert!(refused(value(&[("r-bed", true), ("r-bath", true), ("r-hall", true)], true)).contains("r-hall is not a room"));
        assert!(refused(value(&[("r-bed", true), ("r-bed", true), ("r-bath", true)], true)).contains("listed twice"));
        let stepped = refused(value(&[("r-bed", true), ("r-bath", false)], true));
        assert!(stepped.contains("a step-down in r-bath") && stepped.contains("ledger N-31"), "{stepped}");
        assert!(refused(value(&[("r-bed", true), ("r-bath", true)], false)).contains("threshold"));
        let mut nobody = value(&[("r-bed", true), ("r-bath", true)], true);
        nobody.checked_by = " ".into();
        assert!(refused(nobody).contains("who checked"));
        assert!(validate(&value(&[], true)).is_err(), "no room listed");
    }

    #[test]
    fn the_rooms_come_from_the_document_of_either_format() {
        let plan = serde_json::json!({"name": "Room 1", "ceilingHeightM": 2.5, "walls": [], "openings": [], "furniture": [], "zones": [],
            "rooms": [{"id": "apt-1/bedroom", "name": "Bedroom", "kind": "Bedroom", "polygon": [], "floor": "Vinyl"},
                      {"id": "apt-1/bath", "name": " ", "kind": "Bathroom", "polygon": [], "floor": "Tile"}]})
        .to_string();
        assert_eq!(rooms(FLOOR_PLAN_FORMAT, &plan).unwrap(), [room("apt-1/bedroom", "Bedroom"), room("apt-1/bath", "Bathroom")]);
        let robot = serde_json::json!({"format": SITE_MAP_FORMAT, "rooms": [{"id": "room-1", "kind": null, "polygon": [], "areaM2": 9.0},
            {"id": "room-2", "kind": "Hallway", "polygon": [], "areaM2": 3.0}]})
        .to_string();
        assert_eq!(rooms(SITE_MAP_FORMAT, &robot).unwrap(), [room("room-1", "room-1"), room("room-2", "Hallway")]);
        assert!(rooms("other/1", &robot).is_err());
    }
}
