//! "Exits confirmed" (`DataCategory::ExitsConfirmed`, docs/CLOUD.md, ledger
//! N-22): per apartment, the installer confirms on site every way out
//! against the apartment's confirmed map version: each exit door with its
//! exit zone, and each ground-floor bedroom window with its secure measure
//! (Approved Document O 3.7) or, without one, the exit zone staff added for
//! it. The apartment cannot go live until the item is signed off
//! (`required_for_live`), and a newer map version confirmed reopens it.
//!
//! The value is checked against the version's zone rows and stored with the
//! doors as the rows hold them, so the record says exactly what devices
//! watch (`DeviceMapReply.map.zones`). The commissioning record lists every
//! door and window with whether it is confirmed: anything not in a
//! signed-off item for the confirmed map is UNWATCHED.

use crate::db::Tx;
use crate::error::{ApiError, ApiResult};
use crate::views::{name, zone_view, AptRow, Org, ZoneRow};
use std::collections::HashMap;
use uuid::Uuid;
use vigil_contract::*;

/// What a stored value must hold whatever the map (`commissioning::validate`).
pub fn validate(v: &ExitsConfirmedValue) -> ApiResult<()> {
    check_windows(v)?;
    if v.doors.is_empty() {
        return Err(ApiError::bad_request(
            "an apartment has at least one door out: add the exit zone of each door the map missed, then confirm them",
        ));
    }
    for d in &v.doors {
        crate::zones::check_polygon(&d.polygon, &format!("door zone {}", d.zone_id))?;
    }
    Ok(())
}

/// Who checked, and the windows: listed (or said to be none), each named
/// apart, with a secure measure or else an exit zone.
fn check_windows(v: &ExitsConfirmedValue) -> ApiResult<()> {
    let by = v.confirmed_by.trim();
    if by.is_empty() || by.chars().count() > 80 {
        return Err(ApiError::bad_request("name who checked the exits on site (1-80 characters)"));
    }
    match (v.windows.is_empty(), v.no_ground_floor_bedroom_windows) {
        (true, false) => {
            return Err(ApiError::bad_request(
                "list each ground-floor bedroom window, or say the apartment has none (noGroundFloorBedroomWindows)",
            ))
        }
        (false, true) => return Err(ApiError::bad_request("windows are listed, so the apartment has ground-floor bedroom windows")),
        _ => {}
    }
    let mut names: Vec<String> = Vec::new();
    for w in &v.windows {
        let n = w.name.trim();
        if n.is_empty() || n.chars().count() > 80 {
            return Err(ApiError::bad_request("name each window (1-80 characters)"));
        }
        if names.contains(&n.to_lowercase()) {
            return Err(ApiError::bad_request(format!("two windows are called {n:?}: name each one apart")));
        }
        names.push(n.to_lowercase());
        match (w.secure_measure, w.exit_zone_id.as_deref().map(str::trim)) {
            (SecureMeasure::NoSecureMeasure, None | Some("")) => {
                return Err(ApiError::bad_request(format!(
                    "window {n:?} has no secure measure: add an exit zone for it to the draft map and name that zone here"
                )))
            }
            (SecureMeasure::NoSecureMeasure, Some(_)) | (_, None) => {}
            (_, Some(_)) => {
                return Err(ApiError::bad_request(format!(
                    "window {n:?} has a secure measure: an exit zone is for a window without one"
                )))
            }
        }
    }
    Ok(())
}

/// `v` checked against the exit zones (`ApartmentExit` rows, in map order)
/// of its map version, returned with the doors as the rows hold them: every
/// exit zone that watches no window is a door, and the value lists exactly
/// those. `origins`: from `zones::origins`.
pub fn canonical(
    v: ExitsConfirmedValue,
    exit_zones: &[ZoneRow],
    origins: &HashMap<Uuid, ZoneOrigin>,
) -> ApiResult<ExitsConfirmedValue> {
    // The doors a client sends name their zones; the rest comes from the rows.
    check_windows(&v)?;
    let zone_of = |id: &str| exit_zones.iter().find(|z| z.id.to_string() == id.trim());
    let mut watching: Vec<Uuid> = Vec::new();
    for w in &v.windows {
        if let Some(z) = w.exit_zone_id.as_deref() {
            let row = zone_of(z).ok_or_else(|| {
                ApiError::bad_request(format!("window {:?}: zone {z} is not an exit zone of map v{}", w.name.trim(), v.version))
            })?;
            if watching.contains(&row.id) {
                return Err(ApiError::bad_request(format!("zone {} watches two windows: add an exit zone for each", row.id)));
            }
            watching.push(row.id);
        }
    }
    let expected: Vec<&ZoneRow> = exit_zones.iter().filter(|z| !watching.contains(&z.id)).collect();
    let mut given: Vec<Uuid> = Vec::new();
    for d in &v.doors {
        let row = zone_of(&d.zone_id).ok_or_else(|| {
            ApiError::bad_request(format!("zone {} is not an exit zone of map v{}", d.zone_id, v.version))
        })?;
        if watching.contains(&row.id) {
            return Err(ApiError::bad_request(format!("zone {} watches a window, so it is not a door", row.id)));
        }
        if given.contains(&row.id) {
            return Err(ApiError::bad_request(format!("door zone {} is listed twice", row.id)));
        }
        given.push(row.id);
    }
    let missing: Vec<String> = expected.iter().filter(|z| !given.contains(&z.id)).map(|z| format!("{} ({})", z.label, z.id)).collect();
    if !missing.is_empty() {
        return Err(ApiError::bad_request(format!(
            "every exit door of map v{} is confirmed; missing: {}",
            v.version,
            missing.join(", ")
        )));
    }
    let doors = expected
        .iter()
        .map(|z| {
            Ok(ExitDoor {
                zone_id: z.id.to_string(),
                label: z.label.clone(),
                polygon: zone_view(z)?.polygon,
                origin: origins.get(&z.id).copied().unwrap_or(ZoneOrigin::Proposed),
            })
        })
        .collect::<ApiResult<Vec<_>>>()?;
    let windows = v
        .windows
        .into_iter()
        .map(|w| WindowCheck {
            name: w.name.trim().to_string(),
            secure_measure: w.secure_measure,
            exit_zone_id: w.exit_zone_id.map(|z| z.trim().to_string()),
        })
        .collect();
    let out = ExitsConfirmedValue {
        map_id: v.map_id,
        version: v.version,
        doors,
        windows,
        no_ground_floor_bedroom_windows: v.no_ground_floor_bedroom_windows,
        confirmed_by: v.confirmed_by.trim().to_string(),
    };
    validate(&out)?;
    Ok(out)
}

/// The exit zones of map `map`, in map order.
async fn exit_zones(tx: &mut Tx, map: Uuid) -> ApiResult<Vec<ZoneRow>> {
    Ok(sqlx::query_as::<_, ZoneRow>(
        "select id, map_id, kind, label, polygon, confirmed from zones where map_id = $1 and kind = $2 order by position",
    )
    .bind(map)
    .bind(name(&ZoneKind::ApartmentExit))
    .fetch_all(&mut **tx)
    .await?)
}

/// A submitted value for apartment `scope` of `site`, checked against the
/// apartment's confirmed map and returned as it is stored ([`canonical`]).
pub async fn checked(tx: &mut Tx, site: Uuid, scope: &str, value: serde_json::Value) -> ApiResult<serde_json::Value> {
    let v: ExitsConfirmedValue = serde_json::from_value(value).map_err(|e| ApiError::bad_request(format!("exits confirmed: {e}")))?;
    let map = crate::commissioning::confirmed_map(tx, site, scope, &v.map_id, v.version, "exits are confirmed").await?;
    let zones = exit_zones(tx, map.id).await?;
    let ids: Vec<Uuid> = zones.iter().map(|z| z.id).collect();
    let origins = crate::zones::origins(tx, &ids).await?;
    let v = ExitsConfirmedValue { map_id: map.id.to_string(), ..v };
    Ok(serde_json::to_value(canonical(v, &zones, &origins)?)?)
}

/// Apartment `apt`'s ways out on its commissioning record. `origins`: of
/// every exit zone (`zones::origins`).
pub fn view(org: &Org, apt: &AptRow, origins: &HashMap<Uuid, ZoneOrigin>) -> ApiResult<ApartmentExits> {
    let unknown = |status| ApartmentExits {
        apartment_id: apt.id.to_string(),
        map_id: None,
        version: None,
        status,
        zones: Vec::new(),
        windows: Vec::new(),
        windows_known: false,
    };
    let Some(m) = org.confirmed_map(apt.id) else { return Ok(unknown(ItemStatus::Missing)) };
    let (value, status) = org.version_item::<ExitsConfirmedValue>(apt.id, DataCategory::ExitsConfirmed, m);
    let confirmed = |yes: bool| if yes && status == ItemStatus::SignedOff { ExitWatch::Confirmed } else { ExitWatch::Unwatched };
    let exit = name(&ZoneKind::ApartmentExit);
    let zones = org
        .zones
        .iter()
        .filter(|z| z.map_id == m.id && z.kind == exit)
        .map(|z| {
            let id = z.id.to_string();
            let window = value.as_ref().and_then(|v| v.windows.iter().find(|w| w.exit_zone_id.as_deref() == Some(id.as_str())));
            let door = value.as_ref().is_some_and(|v| v.doors.iter().any(|d| d.zone_id == id));
            Ok(ExitZoneView {
                zone_id: id.clone(),
                label: z.label.clone(),
                polygon: zone_view(z)?.polygon,
                origin: origins.get(&z.id).copied().unwrap_or(ZoneOrigin::Proposed),
                window: window.map(|w| w.name.clone()),
                watch: confirmed(door || window.is_some()),
            })
        })
        .collect::<ApiResult<Vec<_>>>()?;
    let windows = value
        .as_ref()
        .map(|v| {
            v.windows
                .iter()
                .map(|w| ExitWindowView {
                    name: w.name.clone(),
                    secure_measure: w.secure_measure,
                    exit_zone_id: w.exit_zone_id.clone(),
                    watch: confirmed(true),
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(ApartmentExits {
        apartment_id: apt.id.to_string(),
        map_id: Some(m.id.to_string()),
        version: Some(m.version as u32),
        status,
        zones,
        windows,
        windows_known: value.is_some(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zone(n: u128, label: &str) -> ZoneRow {
        ZoneRow {
            id: Uuid::from_u128(n),
            map_id: Uuid::from_u128(100),
            kind: "ApartmentExit".into(),
            label: label.into(),
            polygon: serde_json::json!([[0.0, 0.0], [0.9, 0.0], [0.9, 0.5], [0.0, 0.5]]),
            confirmed: true,
        }
    }

    fn door(n: u128) -> ExitDoor {
        // What a client sends: the zone's id (the cloud fills in the rest from the row).
        ExitDoor { zone_id: Uuid::from_u128(n).to_string(), label: String::new(), polygon: vec![[0.0, 0.0]; 3], origin: ZoneOrigin::Proposed }
    }

    fn value(doors: Vec<ExitDoor>, windows: Vec<WindowCheck>) -> ExitsConfirmedValue {
        ExitsConfirmedValue {
            map_id: Uuid::from_u128(100).to_string(),
            version: 2,
            no_ground_floor_bedroom_windows: windows.is_empty(),
            doors,
            windows,
            confirmed_by: " Installer A. Berg ".into(),
        }
    }

    fn window(name: &str, m: SecureMeasure, zone: Option<u128>) -> WindowCheck {
        WindowCheck { name: name.into(), secure_measure: m, exit_zone_id: zone.map(|z| Uuid::from_u128(z).to_string()) }
    }

    #[test]
    fn the_doors_are_every_exit_zone_that_watches_no_window() {
        let rows = vec![zone(1, "Entrance"), zone(2, "Patio door"), zone(3, "Bedroom window")];
        let origins = HashMap::from([(Uuid::from_u128(2), ZoneOrigin::Added), (Uuid::from_u128(3), ZoneOrigin::Added)]);
        let windows = vec![
            window("Bedroom window, garden side", SecureMeasure::NoSecureMeasure, Some(3)),
            window("Bedroom window, street side", SecureMeasure::LockableLouvredShutters, None),
        ];
        let ok = canonical(value(vec![door(1), door(2)], windows.clone()), &rows, &origins).unwrap();
        assert_eq!(ok.doors.iter().map(|d| (d.label.as_str(), d.origin)).collect::<Vec<_>>(), [("Entrance", ZoneOrigin::Proposed), ("Patio door", ZoneOrigin::Added)]);
        assert_eq!(ok.doors[0].polygon, vec![[0.0, 0.0], [0.9, 0.0], [0.9, 0.5], [0.0, 0.5]], "the door as the row holds it");
        assert_eq!(ok.confirmed_by, "Installer A. Berg");
        let refused = |doors: Vec<ExitDoor>, windows: Vec<WindowCheck>| canonical(value(doors, windows), &rows, &origins).unwrap_err().message;
        assert!(refused(vec![door(1)], windows.clone()).contains("missing: Patio door"), "a door left out");
        assert!(refused(vec![door(1), door(2), door(3)], windows.clone()).contains("watches a window"));
        assert!(refused(vec![door(1), door(2), door(9)], windows.clone()).contains("not an exit zone"));
        assert!(refused(vec![door(1), door(1), door(2)], windows.clone()).contains("listed twice"));
        let two = vec![window("A", SecureMeasure::NoSecureMeasure, Some(3)), window("B", SecureMeasure::NoSecureMeasure, Some(3))];
        assert!(refused(vec![door(1), door(2)], two).contains("watches two windows"));
        // No windows listed: every exit zone is a door.
        assert_eq!(canonical(value(vec![door(1), door(2), door(3)], vec![]), &rows, &origins).unwrap().doors.len(), 3);
    }

    #[test]
    fn nothing_is_assumed_about_windows_or_doors() {
        let mut v = value(vec![door(1)], vec![]);
        v.no_ground_floor_bedroom_windows = false;
        assert!(validate(&v).unwrap_err().message.contains("list each ground-floor bedroom window"), "an empty list is not a statement");
        let mut v = value(vec![door(1)], vec![window("W", SecureMeasure::Grilles, None)]);
        v.no_ground_floor_bedroom_windows = true;
        assert!(validate(&v).is_err());
        assert!(validate(&value(vec![], vec![])).unwrap_err().message.contains("at least one door"));
        assert!(validate(&value(vec![door(1)], vec![window("W", SecureMeasure::NoSecureMeasure, None)])).unwrap_err().message.contains("add an exit zone"));
        assert!(validate(&value(vec![door(1)], vec![window("W", SecureMeasure::Railings, Some(1))])).unwrap_err().message.contains("has a secure measure"));
        assert!(validate(&value(vec![door(1)], vec![window("W", SecureMeasure::Grilles, None), window(" w ", SecureMeasure::Railings, None)])).is_err(), "names apart");
        let mut v = value(vec![door(1)], vec![]);
        v.confirmed_by = "  ".into();
        assert!(validate(&v).is_err(), "who checked");
    }
}
