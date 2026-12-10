//! The demo's device map replies: what the cloud answers each apartment's
//! robot once the Demo is installed ([`crate::demo::onboard`]), from the
//! wing's layout record alone, by the service's own handlers in a private
//! Postgres. The simulator commissions every apartment from them
//! (vigil-contract `fixtures::DEVICE_MAP_REPLIES`, through vigil-nodes
//! `CommissionedMsg::from_reply`), as a device is to commission from the reply it
//! fetches (`GET /device/v1/map`, through its site's gateway; no device fetches it yet, ledger N-32).
//!
//! A reply depends only on the installation: the floor plan imported, its
//! zones confirmed, the step-downs check and the care places entered. The
//! night recording reaches none of it, so the replies never depend on a file
//! a night regenerates. The demo home's file reaches none of it either: the
//! care values are entered after the installation, and no reply carries them.
//!
//! The ids and times are the Demo tenant's: the export's id seed, and the
//! onboarding six hours before the showcase night's 02:00 start, as the
//! export onboards for the showcase recording (its `startClockS`, 7200 s).
//! So each reply names the map ids and times the website's Demo shows,
//! for a showcase recording that names the layout record's apartments.
//! `check` regenerates and compares byte for byte.

use crate::api::router;
use crate::clock::ReplayClock;
use crate::db::{connect, migrate};
use crate::demo::{onboard, read_layout, DEMO_NIGHT_DATE, ONBOARDING_LEAD_H};
use crate::ids::Ids;
use crate::pgtemp::TempPostgres;
use crate::transport::{Transport, NO_BODY};
use crate::AppState;
use axum::http::Method;
use chrono::{DateTime, Duration, TimeZone, Utc};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use vigil_contract::DeviceMapReply;

/// The id seed: the export's ([`crate::export::EXPORT_SEED`]), so the
/// replies' ids are the Demo tenant's.
pub const REPLY_ID_SEED: u64 = crate::export::EXPORT_SEED;

/// The showcase night's start clock, s after the night date's midnight
/// (02:00): vigil-world `WorldConfig::default().start_clock_s`, the
/// published showcase recording's `startClockS`.
pub const SHOWCASE_START_CLOCK_S: i64 = 7200;

/// When the Demo is installed: [`ONBOARDING_LEAD_H`] before the showcase
/// night's start on [`DEMO_NIGHT_DATE`] (the instant the export onboards at
/// for the showcase recording). A stated constant, never read from a recording.
pub fn onboarding_instant() -> DateTime<Utc> {
    let (y, m, d) = DEMO_NIGHT_DATE;
    Utc.with_ymd_and_hms(y, m, d, 0, 0, 0).unwrap() + Duration::seconds(SHOWCASE_START_CLOCK_S) - Duration::hours(ONBOARDING_LEAD_H)
}

fn err(msg: impl Into<String>) -> std::io::Error {
    std::io::Error::other(msg.into())
}

/// Every apartment's reply, by the layout record's apartment id: the
/// layout record at `layout_path` installed in a private Postgres under
/// `scratch`, then each apartment's robot asking for its map through the
/// site's gateway, as a device does.
pub async fn generate(layout_path: &Path, scratch: &Path) -> std::io::Result<BTreeMap<String, DeviceMapReply>> {
    let (_, record) = read_layout(layout_path).map_err(|e| err(e.to_string()))?;
    let pg = TempPostgres::start(scratch).await?;
    let pool = connect(&pg.url).await.map_err(|e| err(format!("connect: {e}")))?;
    migrate(&pool).await.map_err(|e| err(format!("migrate: {e}")))?;
    let clock = ReplayClock::new(onboarding_instant());
    // The export's state: its command key signs nothing here.
    let state = AppState::new(pool.clone(), Arc::new(clock.clone()), Ids::seeded(REPLY_ID_SEED))
        .with_signer(crate::episodes::CommandSigner::generate().0);
    let api = Transport::InProcess(router(state, &[]));
    let installed = onboard(&api, &pool, Some(&clock), onboarding_instant(), &record).await.map_err(|e| err(format!("onboard: {e}")))?;
    let auth = format!("Device {}", installed.gateway_credential);
    let mut replies = BTreeMap::new();
    for a in &record.apartments {
        let robot = installed.devices.get(&a.robot_id).ok_or_else(|| err(format!("{}: no robot {:?} installed", a.id, a.robot_id)))?;
        let reply: DeviceMapReply = api
            .json(Method::GET, &format!("/device/v1/map?source={}", robot.serial), &[("authorization", &auth)], NO_BODY)
            .await
            .map_err(|e| err(format!("{}: the robot's map: {e}", a.id)))?;
        replies.insert(a.id.clone(), reply);
    }
    pool.close().await;
    drop(pg);
    Ok(replies)
}

/// The file's bytes: pretty JSON, keys in order, a final newline.
pub fn to_bytes(replies: &BTreeMap<String, DeviceMapReply>) -> Vec<u8> {
    let mut text = serde_json::to_string_pretty(replies).expect("replies serialise");
    text.push('\n');
    text.into_bytes()
}

/// `out` against a fresh generation's bytes: None when identical, else why not.
pub fn check(out: &Path, fresh: &[u8]) -> Option<String> {
    match std::fs::read(out) {
        Ok(have) if have == fresh => None,
        Ok(have) => Some(format!("{} differs from a fresh generation ({} bytes, fresh {})", out.display(), have.len(), fresh.len())),
        Err(e) => Some(format!("{}: {e}", out.display())),
    }
}
