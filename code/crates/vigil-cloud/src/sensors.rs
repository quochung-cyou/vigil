//! The sensors on a map version (`MapVersionView::sensors`): the robot's own
//! registrations, kept from its document at upload, then each room node
//! camera the installer surveyed (`SensorPlacementValue`) that the robot has
//! not registered, placed by `RegisteredSensor::from_survey` (vigil-contract
//! sitemap.rs): the surveyed position, and the design axes turned from the
//! design heading to the surveyed one (nominal: tilt and roll as designed).

use crate::db::Tx;
use crate::error::ApiResult;
use crate::views::{map_view, MapRow, People, ZoneRow, MAP_COLUMNS};
use chrono::{DateTime, Utc};
use uuid::Uuid;
use vigil_contract::*;

/// One room node's survey: its serial and the installer's value.
pub type Survey = (String, SensorPlacementValue);

/// The room node camera as designed: the one place its `DesignAxes` is
/// built. The axes are vigil_hw's camera basis of the design install; the
/// heading is the chamfer face's outward normal (`FACE_YAW`), what the
/// installer's survey measures, never `CameraBasis::heading_rad` (the optical
/// axis on the floor, 3.4° off the face).
pub fn room_node_camera() -> DesignAxes {
    let b = vigil_hw::room::camera_basis(&vigil_hw::room::INSTALL);
    let f = |v: [f64; 3]| v.map(|c| c as f32);
    DesignAxes { axis: f(b.axis), right: f(b.right), down: f(b.down), heading_rad: vigil_hw::room::FACE_YAW as f32 }
}

/// A room node camera's sensor id on a map.
pub fn camera_id(serial: &str) -> String {
    format!("{serial}-camera")
}

/// Where the map's frame sits on the site plan: a floor plan is the site
/// plan; a robot's map by its registration, none while it is not placed.
fn frame(m: &MapRow) -> ApiResult<Option<SiteRegistration>> {
    if m.format == FLOOR_PLAN_FORMAT {
        return Ok(Some(SiteRegistration {
            site_plan_id: m.id.to_string(),
            map_to_site: [0.0, 0.0, 0.0],
            method: "the floor plan is the site plan".into(),
            residual_m: 0.0,
        }));
    }
    Ok(m.registration.clone().map(serde_json::from_value).transpose()?)
}

/// The map's sensors: its own, then the surveyed room node cameras it does
/// not register (none on a robot's map not yet placed on the site plan).
pub fn placed(m: &MapRow, surveys: &[Survey]) -> ApiResult<Vec<RegisteredSensor>> {
    let mut sensors: Vec<RegisteredSensor> = serde_json::from_value(m.mapped_sensors.clone())?;
    let Some(frame) = frame(m)? else {
        return Ok(sensors);
    };
    let design = room_node_camera();
    for (serial, v) in surveys {
        if sensors.iter().any(|s| &s.device_id == serial && s.kind == SensorKind::CeilingCamera) {
            continue;
        }
        let survey = SensorSurvey { position_site: v.position, heading_rad: v.heading_deg.to_radians(), tolerance_cm: v.tolerance_cm };
        sensors.push(RegisteredSensor::from_survey(camera_id(serial), serial.clone(), SensorKind::CeilingCamera, &survey, &design, &frame));
    }
    Ok(sensors)
}

/// One survey from its item's stored value.
pub fn survey(serial: &str, value: &str) -> ApiResult<Survey> {
    Ok((serial.to_string(), serde_json::from_str(value)?))
}

/// The surveys of an apartment's live room nodes, by serial.
pub async fn surveys(tx: &mut Tx, apartment: Uuid) -> ApiResult<Vec<Survey>> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "select d.serial, i.value::text from commissioning_items i join devices d on i.scope_id = d.id::text \
         where i.category = 'SensorPlacement' and not i.superseded \
         and d.apartment_id = $1 and d.kind = 'RoomNode' and d.state <> 'Retired' order by d.serial",
    )
    .bind(apartment)
    .fetch_all(&mut **tx)
    .await?;
    rows.iter().map(|(s, v)| survey(s, v)).collect()
}

/// A room node's survey was recorded: its apartment's current map versions
/// go on the change feed again, with the sensors they now place.
pub async fn announce(tx: &mut Tx, tenant: Uuid, device: &str, now: DateTime<Utc>) -> ApiResult<()> {
    let Ok(device) = Uuid::parse_str(device) else {
        return Ok(());
    };
    let apartment: Option<Uuid> = sqlx::query_scalar("select apartment_id from devices where id = $1")
        .bind(device)
        .fetch_optional(&mut **tx)
        .await?
        .flatten();
    let Some(apartment) = apartment else {
        return Ok(());
    };
    let maps = sqlx::query_as::<_, MapRow>(&format!(
        "select {MAP_COLUMNS} from site_maps where apartment_id = $1 and status <> 'Superseded' order by version"
    ))
    .bind(apartment)
    .fetch_all(&mut **tx)
    .await?;
    let surveys = surveys(tx, apartment).await?;
    let people = People::load(tx).await?;
    for m in &maps {
        let zones = sqlx::query_as::<_, ZoneRow>("select id, map_id, kind, label, polygon, confirmed from zones where map_id = $1 order by position")
            .bind(m.id)
            .fetch_all(&mut **tx)
            .await?;
        crate::device::record_map(tx, tenant, apartment, &map_view(m, &zones, &surveys, &people)?, now).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: P3, b: [f64; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (*x as f64 - y).abs() < 1e-5)
    }

    fn floor_plan() -> MapRow {
        MapRow {
            id: Uuid::nil(),
            apartment_id: Uuid::nil(),
            version: 1,
            status: "Confirmed".into(),
            source: "FloorPlanImport".into(),
            format: FLOOR_PLAN_FORMAT.into(),
            sha256: String::new(),
            bytes: 0,
            uploaded_by: "admin@example.org".into(),
            created_at: chrono::DateTime::UNIX_EPOCH,
            confirmed_at: None,
            registration: None,
            mapped_sensors: serde_json::json!([]),
        }
    }

    const SERIAL: &str = "VRN-D0001";

    fn survey_at(heading_deg: f32) -> Survey {
        (SERIAL.into(), SensorPlacementValue { position: [3.1, 0.4, 2.36], heading_deg, tolerance_cm: 2.0, surveyed_by: "Installer".into() })
    }

    /// The direction of a vector on the floor, radians CCW from +x.
    fn on_floor(v: P3) -> f64 {
        (v[1] as f64).atan2(v[0] as f64)
    }

    #[test]
    fn the_design_heading_is_the_face_the_installer_measures_not_the_optical_axis() {
        let d = room_node_camera();
        let b = vigil_hw::room::camera_basis(&vigil_hw::room::INSTALL);
        assert_eq!(d.heading_rad, vigil_hw::room::FACE_YAW as f32);
        assert!(close(d.axis, b.axis) && close(d.right, b.right) && close(d.down, b.down), "the axes are vigil_hw's");
        assert!((d.heading_rad as f64 - b.heading_rad).abs() > 0.05, "CameraBasis::heading_rad is 3.4° off the face");
    }

    #[test]
    fn a_unit_surveyed_at_the_design_heading_keeps_the_design_axes() {
        let b = vigil_hw::room::camera_basis(&vigil_hw::room::INSTALL);
        let s = placed(&floor_plan(), &[survey_at(135.0)]).unwrap();
        assert_eq!(s.len(), 1);
        let c = &s[0];
        assert_eq!((c.sensor_id.as_str(), c.device_id.as_str(), c.kind), ("VRN-D0001-camera", SERIAL, SensorKind::CeilingCamera));
        assert!(close(c.axis, b.axis) && close(c.right, b.right) && close(c.down, b.down), "not turned");
        assert_eq!(c.position, [3.1, 0.4, 2.36], "a floor plan is the site plan");
        assert_eq!((c.method.as_str(), c.residual, c.residual_unit.as_str(), c.observations), (SURVEY_METHOD, 2.0, "cm", 1));
        // Had the optical axis's floor direction been taken as the design heading, the same survey would turn the camera.
        let wrong = DesignAxes { heading_rad: b.heading_rad as f32, ..room_node_camera() };
        let (_, v) = survey_at(135.0);
        let turned = RegisteredSensor::from_survey(
            camera_id(SERIAL),
            SERIAL.into(),
            SensorKind::CeilingCamera,
            &SensorSurvey { position_site: v.position, heading_rad: v.heading_deg.to_radians(), tolerance_cm: v.tolerance_cm },
            &wrong,
            &frame(&floor_plan()).unwrap().unwrap(),
        );
        assert!((on_floor(turned.axis) - b.heading_rad).abs() > 0.05);
    }

    #[test]
    fn a_unit_surveyed_a_quarter_turn_round_has_its_camera_turned_with_it() {
        let b = vigil_hw::room::camera_basis(&vigil_hw::room::INSTALL);
        let c = &placed(&floor_plan(), &[survey_at(225.0)]).unwrap()[0];
        let turn = (on_floor(c.axis) - b.heading_rad).rem_euclid(std::f64::consts::TAU);
        assert!((turn - std::f64::consts::FRAC_PI_2).abs() < 1e-5, "{turn}");
        assert!((c.axis[2] as f64 - b.axis[2]).abs() < 1e-6, "the tilt is as designed");
    }

    #[test]
    fn a_robot_map_places_surveys_through_its_registration_and_keeps_its_own() {
        let robot_map = |registration: Option<serde_json::Value>, own: serde_json::Value| MapRow {
            source: "RobotMapping".into(),
            format: SITE_MAP_FORMAT.into(),
            registration,
            mapped_sensors: own,
            ..floor_plan()
        };
        assert!(placed(&robot_map(None, serde_json::json!([])), &[survey_at(135.0)]).unwrap().is_empty(), "not placed on the plan");
        let reg = SiteRegistration { site_plan_id: "apt-plan".into(), map_to_site: [1.0, 2.0, std::f32::consts::FRAC_PI_2], method: "plan walls".into(), residual_m: 0.03 };
        let c = &placed(&robot_map(Some(serde_json::to_value(&reg).unwrap()), serde_json::json!([])), &[survey_at(135.0)]).unwrap()[0];
        let back = reg.map_to_site_point(c.position);
        assert!(close(back, [3.1, 0.4, 2.36]), "the survey is in the site frame, the sensor in the map's");
        let mut own = c.clone();
        own.method = "robot registration".into();
        let kept = placed(&robot_map(Some(serde_json::to_value(&reg).unwrap()), serde_json::to_value([&own]).unwrap()), &[survey_at(135.0)]).unwrap();
        assert_eq!(kept.iter().map(|s| s.method.as_str()).collect::<Vec<_>>(), vec!["robot registration"], "the robot's registration wins");
    }
}
