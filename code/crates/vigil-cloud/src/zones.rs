//! The zones of a draft map, as staff review them before confirming it:
//! every zone gets an explicit decision (accepted or rejected, none by
//! default), staff can add a zone the map did not propose (an exit door the
//! robot's scan missed, the exit zone of a window with no secure measure)
//! and correct a zone's polygon. Ledger N-22.
//!
//! A zone is a row of `zones` (0001): added zones are inserted after the
//! map's own, edits update the row in place. Where a zone came from
//! (`ZoneOrigin`) is the audit log's record of it (`zone.add`, `zone.edit`,
//! `zone.reject`, each naming the zone's id), never its label or kind. A
//! confirmed map's zones change only with a new map version.

use crate::api::{trimmed, uuid};
use crate::auth::{access, Caller};
use crate::db::{audit, tenant_tx, Tx};
use crate::error::{ApiError, ApiResult};
use crate::views::{map_view, name, MapRow, People, ZoneRow, MAP_COLUMNS};
use crate::AppState;
use axum::extract::{Path, State};
use axum::Json;
use std::collections::HashMap;
use uuid::Uuid;
use vigil_contract::*;

/// The audit actions of a zone's review.
pub const ZONE_ADD: &str = "zone.add";
pub const ZONE_EDIT: &str = "zone.edit";
pub const ZONE_REJECT: &str = "zone.reject";

/// Why a keep-out zone is refused, drawn or imported: the robot plans on its
/// occupancy grid alone and honours no commissioned zone yet, so one would be
/// protection on paper only (ledger N-31, N-32).
pub const KEEP_OUT_NOT_YET: &str =
    "keep-out zones are not accepted yet: the robot does not honour them until its keep-out mask lands (ledger N-32)";

/// The smallest floor area a zone staff draw may enclose, m² [D]: a point
/// list that collapses to a line (a mistyped point) would watch nothing. A
/// doorway's exit zone is about 0.45 m² (0.9 m wide, 0.5 m deep).
pub const MIN_DRAWN_ZONE_AREA_M2: f64 = 0.01;

/// A zone's audit target: `zone:<id> <kind> on map:<map>`. Its first word
/// names the zone (`origins` reads it); no free text (labels stay out of
/// the audit log).
pub fn target(zone: Uuid, kind: &str, map: Uuid) -> String {
    format!("zone:{zone} {kind} on map:{map}")
}

/// A floor polygon as the zone rows and views hold it (`views::zone_view`
/// parses `[[x, y], ...]`): at least 3 points, every coordinate finite.
pub fn check_polygon(p: &[P2], what: &str) -> ApiResult<()> {
    if p.len() < 3 || p.iter().flatten().any(|v| !v.is_finite()) {
        return Err(ApiError::bad_request(format!("{what}: a polygon of at least 3 finite points [x, y], metres")));
    }
    Ok(())
}

/// A polygon staff draw (`AddZoneRequest`, `EditZoneRequest`): as
/// [`check_polygon`], enclosing at least [`MIN_DRAWN_ZONE_AREA_M2`].
pub fn check_drawn_polygon(p: &[P2]) -> ApiResult<()> {
    check_polygon(p, "polygon")?;
    let n = p.len();
    let twice: f64 = (0..n)
        .map(|i| {
            let (a, b) = (p[i], p[(i + 1) % n]);
            a[0] as f64 * b[1] as f64 - b[0] as f64 * a[1] as f64
        })
        .sum();
    if (twice / 2.0).abs() < MIN_DRAWN_ZONE_AREA_M2 {
        return Err(ApiError::bad_request(format!(
            "polygon: its points enclose less than {MIN_DRAWN_ZONE_AREA_M2} m² (check each [x, y], metres)"
        )));
    }
    Ok(())
}

/// Staff's decisions on a draft map's zones (`ConfirmMapRequest`): the
/// accepted and the rejected zones, which together must be exactly the
/// map's zones (`known`), none listed twice or in both lists, none
/// unknown. Otherwise a 400 that says what is wrong.
pub fn decisions(known: &[Uuid], accepted: &[String], rejected: &[String]) -> ApiResult<(Vec<Uuid>, Vec<Uuid>)> {
    let parse = |list: &[String], field: &str| -> ApiResult<Vec<Uuid>> {
        let mut out: Vec<Uuid> = Vec::with_capacity(list.len());
        for z in list {
            let id = Uuid::parse_str(z.trim())
                .ok()
                .filter(|id| known.contains(id))
                .ok_or_else(|| ApiError::bad_request(format!("zone {z} is not part of this map")))?;
            if out.contains(&id) {
                return Err(ApiError::bad_request(format!("zone {id} is listed twice in {field}")));
            }
            out.push(id);
        }
        Ok(out)
    };
    let a = parse(accepted, "zoneIds")?;
    let r = parse(rejected, "rejectedZoneIds")?;
    if let Some(z) = a.iter().find(|z| r.contains(z)) {
        return Err(ApiError::bad_request(format!("zone {z} is both accepted and rejected")));
    }
    let undecided: Vec<String> = known.iter().filter(|z| !a.contains(z) && !r.contains(z)).map(Uuid::to_string).collect();
    if !undecided.is_empty() {
        return Err(ApiError::bad_request(format!(
            "{} of the map's {} zones are undecided: accept or reject each one ({})",
            undecided.len(),
            known.len(),
            undecided.join(", ")
        )));
    }
    Ok((a, r))
}

/// Where each of `zones` came from, from the audit log: `Added` if staff
/// added it, `Edited` if staff corrected the polygon of a proposed one,
/// else `Proposed`.
pub async fn origins(tx: &mut Tx, zones: &[Uuid]) -> ApiResult<HashMap<Uuid, ZoneOrigin>> {
    let mut out: HashMap<Uuid, ZoneOrigin> = zones.iter().map(|z| (*z, ZoneOrigin::Proposed)).collect();
    if zones.is_empty() {
        return Ok(out);
    }
    let names: Vec<String> = zones.iter().map(|z| format!("zone:{z}")).collect();
    let rows: Vec<(String, String)> = sqlx::query_as(
        "select action, split_part(target, ' ', 1) from audit_log where action = any($1) and split_part(target, ' ', 1) = any($2)",
    )
    .bind([ZONE_ADD, ZONE_EDIT].map(String::from).to_vec())
    .bind(&names)
    .fetch_all(&mut **tx)
    .await?;
    for (action, zone) in rows {
        let Some(id) = zone.strip_prefix("zone:").and_then(|s| Uuid::parse_str(s).ok()) else { continue };
        let Some(o) = out.get_mut(&id) else { continue };
        match action.as_str() {
            ZONE_ADD => *o = ZoneOrigin::Added,
            ZONE_EDIT if *o == ZoneOrigin::Proposed => *o = ZoneOrigin::Edited,
            _ => {}
        }
    }
    Ok(out)
}

/// The draft map `map`, locked for this transaction; 409 for a confirmed or
/// superseded one.
async fn draft(tx: &mut Tx, map: Uuid) -> ApiResult<MapRow> {
    let m = sqlx::query_as::<_, MapRow>(&format!("select {MAP_COLUMNS} from site_maps where id = $1 for update"))
        .bind(map)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or_else(|| ApiError::not_found("map"))?;
    if m.status != "Draft" {
        return Err(ApiError::conflict("zones are added and edited on a draft map only; a confirmed map changes with a new version"));
    }
    Ok(m)
}

/// The draft's view after a change, also on the change feed (the review
/// open elsewhere sees it).
async fn changed(tx: &mut Tx, tenant: Uuid, m: &MapRow, now: chrono::DateTime<chrono::Utc>) -> ApiResult<MapVersionView> {
    let zones = sqlx::query_as::<_, ZoneRow>("select id, map_id, kind, label, polygon, confirmed from zones where map_id = $1 order by position")
        .bind(m.id)
        .fetch_all(&mut **tx)
        .await?;
    let people = People::load(tx).await?;
    let view = map_view(m, &zones, &crate::sensors::surveys(tx, m.apartment_id).await?, &people)?;
    crate::device::record_map(tx, tenant, m.apartment_id, &view, now).await?;
    Ok(view)
}

/// `POST .../maps/{map}/zones`: a zone staff add to a draft map, after its
/// own (it awaits a decision like the others). Confirming a map is a nurse's
/// or an admin's (`require_clinical`, as `confirm_map`); so is shaping its zones.
pub async fn add(
    State(state): State<AppState>,
    caller: Caller,
    Path((tenant, map)): Path<(String, String)>,
    Json(r): Json<AddZoneRequest>,
) -> ApiResult<Json<MapVersionView>> {
    let acc = access(&state, &caller, &tenant).await?;
    acc.require_clinical()?;
    let map = uuid(&map, "map")?;
    let label = trimmed(&r.label, "label", 80)?;
    if r.kind == ZoneKind::KeepOut {
        return Err(ApiError::bad_request(KEEP_OUT_NOT_YET));
    }
    check_drawn_polygon(&r.polygon)?;
    let now = state.clock.now();
    let mut tx = tenant_tx(&state.pool, acc.tenant).await?;
    let m = draft(&mut tx, map).await?;
    let position: i32 = sqlx::query_scalar("select coalesce(max(position) + 1, 0) from zones where map_id = $1")
        .bind(map)
        .fetch_one(&mut *tx)
        .await?;
    let id = state.ids.uuid();
    let kind = name(&r.kind);
    sqlx::query("insert into zones (id, tenant_id, map_id, position, kind, label, polygon) values ($1, $2, $3, $4, $5, $6, $7)")
        .bind(id)
        .bind(acc.tenant)
        .bind(map)
        .bind(position)
        .bind(&kind)
        .bind(&label)
        .bind(serde_json::to_value(&r.polygon)?)
        .execute(&mut *tx)
        .await?;
    audit(&mut tx, acc.tenant, now, &acc.actor(), ZONE_ADD, &target(id, &kind, map)).await?;
    let view = changed(&mut tx, acc.tenant, &m, now).await?;
    tx.commit().await?;
    Ok(Json(view))
}

/// `PATCH .../maps/{map}/zones/{zone}`: staff correct a zone's polygon on a
/// draft map, in place (same roles as [`add`]).
pub async fn edit(
    State(state): State<AppState>,
    caller: Caller,
    Path((tenant, map, zone)): Path<(String, String, String)>,
    Json(r): Json<EditZoneRequest>,
) -> ApiResult<Json<MapVersionView>> {
    let acc = access(&state, &caller, &tenant).await?;
    acc.require_clinical()?;
    let map = uuid(&map, "map")?;
    let zone = uuid(&zone, "zone")?;
    check_drawn_polygon(&r.polygon)?;
    let now = state.clock.now();
    let mut tx = tenant_tx(&state.pool, acc.tenant).await?;
    let m = draft(&mut tx, map).await?;
    let kind: String = sqlx::query_scalar("update zones set polygon = $1 where id = $2 and map_id = $3 returning kind")
        .bind(serde_json::to_value(&r.polygon)?)
        .bind(zone)
        .bind(map)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| ApiError::not_found("zone of this map"))?;
    audit(&mut tx, acc.tenant, now, &acc.actor(), ZONE_EDIT, &target(zone, &kind, map)).await?;
    let view = changed(&mut tx, acc.tenant, &m, now).await?;
    tx.commit().await?;
    Ok(Json(view))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(n: u128) -> Vec<Uuid> {
        (1..=n).map(Uuid::from_u128).collect()
    }

    fn s(v: &[Uuid]) -> Vec<String> {
        v.iter().map(Uuid::to_string).collect()
    }

    #[test]
    fn every_zone_needs_exactly_one_decision() {
        let z = ids(3);
        let (a, r) = decisions(&z, &s(&z[..2]), &s(&z[2..])).unwrap();
        assert_eq!((a, r), (z[..2].to_vec(), z[2..].to_vec()));
        let refused = |a: &[Uuid], r: &[Uuid]| decisions(&z, &s(a), &s(r)).unwrap_err();
        let undecided = refused(&z[..1], &z[2..]);
        assert_eq!(undecided.status, axum::http::StatusCode::BAD_REQUEST);
        assert!(undecided.message.contains("1 of the map's 3 zones are undecided") && undecided.message.contains(&z[1].to_string()));
        assert!(refused(&[], &[]).message.contains("3 of the map's 3"), "nothing is accepted by default");
        assert!(refused(&z, &z[..1]).message.contains("both accepted and rejected"));
        assert!(refused(&[z[0], z[0], z[1]], &z[2..]).message.contains("listed twice"));
        let unknown = decisions(&z, &[s(&z).join(""), z[1].to_string()], &s(&z[2..])).unwrap_err();
        assert!(unknown.message.contains("is not part of this map"));
        assert!(decisions(&z, &[Uuid::from_u128(9).to_string()], &s(&z)).unwrap_err().message.contains("not part of this map"));
        // A map with no zones is confirmed with two empty lists.
        assert_eq!(decisions(&[], &[], &[]).unwrap(), (vec![], vec![]));
    }

    #[test]
    fn a_drawn_polygon_has_three_finite_points_and_an_area() {
        assert!(check_drawn_polygon(&[[0.0, 0.0], [0.9, 0.0], [0.9, 0.5], [0.0, 0.5]]).is_ok());
        assert!(check_drawn_polygon(&[[0.0, 0.0], [0.9, 0.0]]).is_err(), "two points");
        assert!(check_drawn_polygon(&[[0.0, 0.0], [f32::INFINITY, 0.0], [0.9, 0.5]]).is_err(), "not finite");
        assert!(check_drawn_polygon(&[[0.0, 0.0], [1.0, 1.0], [2.0, 2.0]]).is_err(), "collapsed to a line");
        // Either winding.
        assert!(check_drawn_polygon(&[[0.0, 0.5], [0.9, 0.5], [0.9, 0.0], [0.0, 0.0]]).is_ok());
    }

    #[test]
    fn a_zones_audit_target_names_it_first() {
        let (z, m) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let t = target(z, "ApartmentExit", m);
        assert_eq!(t.split(' ').next(), Some(format!("zone:{z}").as_str()));
        assert!(t.ends_with(&format!("on map:{m}")));
    }
}
