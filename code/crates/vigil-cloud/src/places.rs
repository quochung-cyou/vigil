//! The robot's care places (`DataCategory::CarePlaces`, `CarePlacesValue`):
//! where it docks and waits, and the walking aid's places, entered by staff
//! for one confirmed map version in that map's frame. A fall response stands
//! the robot down to its wait point, so a map version without them leaves the
//! robot nowhere to go.
//!
//! They enter only as staff (or the Demo's admin) submit them through the
//! commissioning route; the cloud never copies them from a map document's
//! classifier (ledger N-35). A submitted value is checked against the
//! confirmed version: the wait point, the aid's bedside place and the
//! stand-up point lie in one of its rooms, and the dock lies in a room or
//! within the robot's radius of a room's edge (its centre sits off the wall
//! it docks against) [D]. Devices receive the value with the map
//! (`DeviceMapReply::care_places`) only for the version it names.
//!
//! An item stored before B31c is read as what it is ([`classify`]), never
//! converted and never rewritten: a map confirmation's copy of the
//! classifier's places (`{from, places}`, commissioning::map_items until
//! B31c), or a free-form object the commissioning route took then. Neither is
//! places staff entered, so neither is delivered (the reply logs why, with
//! the item's id) nor signed off.

use crate::db::Tx;
use crate::error::{ApiError, ApiResult};
use crate::views::name;
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde::Serialize;
use uuid::Uuid;
use vigil_contract::*;

/// How far the dock's centre may lie outside every room: the robot's base
/// radius (vigil-hw `RobotDesign::DEFAULT`), metres.
pub fn dock_margin_m() -> f64 {
    vigil_hw::design::RobotDesign::DEFAULT.base_radius
}

#[derive(Deserialize)]
struct DocRooms {
    rooms: Vec<DocRoom>,
}

#[derive(Deserialize)]
struct DocRoom {
    polygon: Vec<P2>,
}

/// The room polygons of a map version's document (either format), in its frame.
pub fn room_polygons(format: &str, document: &str) -> ApiResult<Vec<Vec<P2>>> {
    if format != SITE_MAP_FORMAT && format != FLOOR_PLAN_FORMAT {
        return Err(ApiError::internal(format!("map format {format:?} has no rooms the cloud reads")));
    }
    let doc: DocRooms = serde_json::from_str(document).map_err(|e| ApiError::internal(format!("map document rooms: {e}")))?;
    Ok(doc.rooms.into_iter().map(|r| r.polygon).filter(|p| p.len() >= 3).collect())
}

/// What a stored value must hold whatever the map: finite numbers.
pub fn validate(v: &CarePlacesValue) -> ApiResult<()> {
    let p = &v.places;
    let numbers = p.dock.iter().chain(&p.wait_point).chain(&p.aid_bedside).chain(&p.stand_up).chain([&p.aid_parked_yaw]);
    if numbers.into_iter().any(|x| !x.is_finite()) {
        return Err(ApiError::bad_request("care places are finite metres and radians in the map's frame"));
    }
    Ok(())
}

fn distance_to_segment(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len2 = dx * dx + dy * dy;
    let t = if len2 == 0.0 { 0.0 } else { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len2).clamp(0.0, 1.0) };
    let (x, y) = (a[0] + t * dx - p[0], a[1] + t * dy - p[1]);
    (x * x + y * y).sqrt()
}

/// The distance from `p` to the nearest edge of `poly`, metres.
fn distance_to_edge(p: P2, poly: &[P2]) -> f64 {
    let f = |q: P2| [q[0] as f64, q[1] as f64];
    (0..poly.len()).map(|i| distance_to_segment(f(p), f(poly[i]), f(poly[(i + 1) % poly.len()]))).fold(f64::INFINITY, f64::min)
}

/// `v` checked against the rooms of its map version (see the module's rule).
pub fn check_in_rooms(v: &CarePlacesValue, rooms: &[Vec<P2>]) -> ApiResult<()> {
    validate(v)?;
    let inside = |p: P2| rooms.iter().any(|r| point_in_polygon(p, r));
    let p = &v.places;
    for (what, point) in [("waitPoint", p.wait_point), ("aidBedside", p.aid_bedside), ("standUp", p.stand_up)] {
        if !inside(point) {
            return Err(ApiError::bad_request(format!("{what} {point:?} is in none of map v{}'s rooms", v.version)));
        }
    }
    let dock = [p.dock[0], p.dock[1]];
    let margin = dock_margin_m();
    if !inside(dock) && !rooms.iter().any(|r| distance_to_edge(dock, r) <= margin) {
        return Err(ApiError::bad_request(format!(
            "dock {dock:?} is in none of map v{}'s rooms, nor within the robot's radius ({margin} m) of one",
            v.version
        )));
    }
    Ok(())
}

/// A submitted value for apartment `scope` of `site`, checked against the
/// apartment's confirmed map and returned as it is stored.
pub async fn checked(tx: &mut Tx, site: Uuid, scope: &str, value: serde_json::Value) -> ApiResult<serde_json::Value> {
    let v: CarePlacesValue = serde_json::from_value(value).map_err(|e| ApiError::bad_request(format!("care places: {e}")))?;
    let map = crate::commissioning::confirmed_map(tx, site, scope, &v.map_id, v.version, "care places are entered").await?;
    let v = CarePlacesValue { map_id: map.id.to_string(), ..v };
    check_in_rooms(&v, &room_polygons(&map.format, &map.document)?)?;
    Ok(serde_json::to_value(v)?)
}

/// The apartment's current care places, when they name map `map` version
/// `version` (what `DeviceMapReply::care_places` carries).
pub async fn for_reply(tx: &mut Tx, apt: Uuid, map: Uuid, version: i32) -> ApiResult<Option<CarePlacesValue>> {
    let item: Option<(Uuid, serde_json::Value)> =
        sqlx::query_as("select id, value from commissioning_items where not superseded and scope_id = $1 and category = $2")
            .bind(apt.to_string())
            .bind(name(&DataCategory::CarePlaces))
            .fetch_optional(&mut **tx)
            .await?;
    let Some((id, value)) = item else { return Ok(None) };
    match delivered(id, &value, map, version)? {
        Delivery::Places(v) => Ok(Some(v)),
        Delivery::Withheld(line) => {
            eprintln!("vigil-cloud: {line}");
            Ok(None)
        }
    }
}

/// Why a stored value is not places staff entered (a value stored before B31c).
pub const CLASSIFIER_PROPOSAL: &str = "classifier proposal (N-35), not staff-entered";
pub const FREE_FORM: &str = "free-form value entered before B31c";

/// A stored CarePlaces value (`commissioning_items.value`), as the device
/// reply, the sign-off and `vigil_cloud places-audit` (places_audit.rs) read it.
#[derive(Debug, PartialEq)]
pub enum Stored {
    /// Places staff entered: a `CarePlacesValue`, exactly.
    Entered(CarePlacesValue),
    /// A value stored before B31c that is no places staff entered, and why
    /// ([`CLASSIFIER_PROPOSAL`], [`FREE_FORM`]). It stays on the record as it was.
    Legacy(&'static str),
}

/// What commissioning::map_items stored for a robot's map until B31c: the
/// map version it came from and the classifier's places, as written.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ClassifierCopy {
    from: CopiedFrom,
    places: MappedPlaces,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CopiedFrom {
    map_id: String,
    version: i32,
    format: String,
}

/// Whether `stored` has the shape of `typed` (the same value written back by
/// its type): the same keys in every object, the same length of every array.
/// Numbers are compared by place only, since an f32 written back is not the
/// stored decimal's text.
fn same_shape(stored: &serde_json::Value, typed: &serde_json::Value) -> bool {
    use serde_json::Value as V;
    match (stored, typed) {
        (V::Object(a), V::Object(b)) => a.len() == b.len() && a.iter().all(|(k, v)| b.get(k).is_some_and(|w| same_shape(v, w))),
        (V::Array(a), V::Array(b)) => a.len() == b.len() && a.iter().zip(b).all(|(v, w)| same_shape(v, w)),
        (V::Number(_), V::Number(_)) | (V::Null, V::Null) | (V::Bool(_), V::Bool(_)) | (V::String(_), V::String(_)) => true,
        _ => false,
    }
}

/// `value` as a `T` when it is one exactly: it reads as a `T` and has the
/// shape a `T` writes (no key missing, none added).
fn exactly<T: Serialize + DeserializeOwned>(value: &serde_json::Value) -> Option<T> {
    match serde_json::from_value::<T>(value.clone()) {
        Ok(t) if serde_json::to_value(&t).is_ok_and(|w| same_shape(value, &w)) => Some(t),
        _ => None,
    }
}

/// Which shape a stored value is: the places staff entered, one of the two
/// shapes stored before B31c, or (`Err`, naming what was found) no value a
/// path ever stored: the commissioning route only ever took non-empty objects.
pub fn classify(value: &serde_json::Value) -> Result<Stored, String> {
    if let Some(v) = exactly::<CarePlacesValue>(value) {
        return Ok(Stored::Entered(v));
    }
    if exactly::<ClassifierCopy>(value).is_some() {
        return Ok(Stored::Legacy(CLASSIFIER_PROPOSAL));
    }
    use serde_json::Value as V;
    let found = match value {
        V::Object(o) if !o.is_empty() => return Ok(Stored::Legacy(FREE_FORM)),
        V::Object(_) => "an empty object",
        V::Array(_) => "an array",
        V::String(_) => "a string",
        V::Number(_) => "a number",
        V::Bool(_) => "a boolean",
        V::Null => "null",
    };
    Err(format!("the stored care places value is {found}, which no commissioning path stores"))
}

/// What the device reply does with a stored item.
#[derive(Debug, PartialEq)]
enum Delivery {
    Places(CarePlacesValue),
    /// Not delivered: the line logged, naming the item and why.
    Withheld(String),
}

/// The reply's reading of stored item `id` (`value`) for map `map` version
/// `version`: the places when staff entered them for this version
/// (commissioning::names_version), else the logged reason.
fn delivered(id: Uuid, value: &serde_json::Value, map: Uuid, version: i32) -> ApiResult<Delivery> {
    let why = match classify(value).map_err(|found| ApiError::internal(format!("care places item {id}: {found}")))? {
        Stored::Entered(v) if crate::commissioning::names_version(value, map, version) => return Ok(Delivery::Places(v)),
        Stored::Entered(v) => format!("entered for map {} v{}", v.map_id, v.version),
        Stored::Legacy(reason) => reason.to_string(),
    };
    Ok(Delivery::Withheld(format!("care places item {id} not delivered with map {map} v{version}: {why}")))
}

/// Why a stored value cannot be signed off (commissioning::sign_off_refusal):
/// it is not places staff entered.
pub fn sign_off_refusal(value: &serde_json::Value) -> Option<String> {
    match classify(value) {
        Ok(Stored::Entered(_)) => None,
        Ok(Stored::Legacy(reason)) => Some(format!("care places not signed off: {reason}; staff enter them for the confirmed map")),
        Err(found) => Some(format!("care places not signed off: {found}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(dock: [f32; 3], wait: P2) -> CarePlacesValue {
        CarePlacesValue {
            map_id: "m".into(),
            version: 1,
            places: ApartmentPlaces { dock, wait_point: wait, aid_bedside: [1.85, 1.9], stand_up: [1.3, 1.95], aid_parked_yaw: 0.0 },
        }
    }

    #[test]
    fn the_places_lie_in_the_maps_rooms_and_the_dock_within_the_robots_radius_of_one() {
        let bedroom = vec![[0.0, 0.0], [4.5, 0.0], [4.5, 4.0], [0.0, 4.0]];
        let rooms = [bedroom];
        // The simulated apartment's own places (vigil-world apartment.rs) pass.
        assert!(check_in_rooms(&value([0.45, 1.70, 1.570_796_4], [3.6, 1.2]), &rooms).is_ok());
        // The boundary from both sides: a dock 0.225 m outside the wall it backs onto (within the
        // robot's 0.23 m radius) passes, one 0.235 m outside does not.
        assert_eq!(dock_margin_m(), 0.23);
        assert!(check_in_rooms(&value([-0.225, 1.7, 0.0], [3.6, 1.2]), &rooms).is_ok());
        let far = check_in_rooms(&value([-0.235, 1.7, 0.0], [3.6, 1.2]), &rooms).unwrap_err().message;
        assert!(far.contains("dock") && far.contains("robot's radius"), "{far}");
        let out = check_in_rooms(&value([0.45, 1.7, 0.0], [5.0, 1.2]), &rooms).unwrap_err().message;
        assert!(out.contains("waitPoint"), "{out}");
        assert!(validate(&value([f32::NAN, 1.7, 0.0], [3.6, 1.2])).is_err());
    }

    #[test]
    fn the_value_is_flat_in_the_json() {
        let v = serde_json::to_value(value([0.45, 1.7, 0.0], [3.6, 1.2])).unwrap();
        assert_eq!(v["mapId"], "m");
        assert_eq!(v["waitPoint"], serde_json::json!([3.6f32, 1.2f32]));
        assert!(v.get("places").is_none());
        assert_eq!(serde_json::from_value::<CarePlacesValue>(v).unwrap(), value([0.45, 1.7, 0.0], [3.6, 1.2]));
    }

    /// A care places item 4d9a1cf2 stored, read back from its own database
    /// (tests/fixtures/care_places_before_b31c.json; how, in its provenance).
    fn before_b31c(row: &str) -> (Uuid, serde_json::Value) {
        let f: serde_json::Value = serde_json::from_str(include_str!("../tests/fixtures/care_places_before_b31c.json")).unwrap();
        let r = &f["rows"][row];
        (r["itemId"].as_str().unwrap().parse().unwrap(), serde_json::from_str(r["valueText"].as_str().unwrap()).unwrap())
    }

    /// The device reply's reader on each shape a care places item was ever
    /// stored in: what it delivers, the line it logs when it delivers none,
    /// and the sign-off's refusal.
    #[test]
    fn the_reply_reads_each_stored_shape_as_what_it_is() {
        let map = Uuid::from_u128(7);
        let withheld = |id: Uuid, version: i32, why: &str| Delivery::Withheld(format!("care places item {id} not delivered with map {map} v{version}: {why}"));
        // A map confirmation's copy of the classifier's places, with every point or with none.
        for row in ["classifierCopy", "classifierCopyAllNull"] {
            let (id, stored) = before_b31c(row);
            assert_eq!(classify(&stored), Ok(Stored::Legacy(CLASSIFIER_PROPOSAL)), "{row}");
            assert_eq!(delivered(id, &stored, map, 1).unwrap(), withheld(id, 1, "classifier proposal (N-35), not staff-entered"), "{row}");
            assert!(sign_off_refusal(&stored).is_some_and(|why| why.contains(CLASSIFIER_PROPOSAL)), "{row}");
        }
        // A free-form object the commissioning route took before B31c.
        let (id, stored) = before_b31c("freeForm");
        assert_eq!(classify(&stored), Ok(Stored::Legacy(FREE_FORM)));
        assert_eq!(delivered(id, &stored, map, 1).unwrap(), withheld(id, 1, "free-form value entered before B31c"));
        assert!(sign_off_refusal(&stored).is_some_and(|why| why.contains(FREE_FORM)));
        // The places staff entered, as places::checked stores them: delivered for the version they
        // name only, signed off.
        let id = Uuid::from_u128(1);
        let entered = CarePlacesValue { map_id: map.to_string(), ..value([0.45, 1.7, 0.0], [3.6, 1.2]) };
        let stored = serde_json::to_value(&entered).unwrap();
        assert_eq!(delivered(id, &stored, map, 1).unwrap(), Delivery::Places(entered.clone()));
        assert_eq!(delivered(id, &stored, map, 2).unwrap(), withheld(id, 2, &format!("entered for map {map} v1")));
        assert_eq!(sign_off_refusal(&stored), None);
        // Only exactly that shape: one key more or one less is not places staff entered.
        let mut more = stored.clone();
        more["note"] = serde_json::json!("by the window");
        let mut less = stored.clone();
        less.as_object_mut().unwrap().remove("aidParkedYaw");
        let mut copy_more = before_b31c("classifierCopy").1;
        copy_more["from"]["by"] = serde_json::json!("installer");
        for v in [more, less, copy_more] {
            assert_eq!(classify(&v), Ok(Stored::Legacy(FREE_FORM)), "{v}");
        }
        // A value no path ever stored is a loud error naming what was found, never None.
        let found = [
            ("null", serde_json::json!(null)),
            ("a string", serde_json::json!("dock")),
            ("an array", serde_json::json!([0.4, 1.7])),
            ("a number", serde_json::json!(1)),
            ("a boolean", serde_json::json!(true)),
            ("an empty object", serde_json::json!({})),
        ];
        for (what, v) in found {
            let e = delivered(id, &v, map, 1).unwrap_err();
            assert_eq!(e.status, axum::http::StatusCode::INTERNAL_SERVER_ERROR, "{what}");
            assert_eq!(e.message, format!("care places item {id}: the stored care places value is {what}, which no commissioning path stores"));
            assert!(sign_off_refusal(&v).is_some_and(|why| why.contains(what)), "{what}");
        }
    }
}
