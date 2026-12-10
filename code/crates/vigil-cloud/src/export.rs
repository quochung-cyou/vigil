//! The Demo tenant for the static website: onboard it and replay its night
//! in a private Postgres, then write every API response the dashboard
//! reads for it, produced by the service's own handlers, as files whose
//! paths are the API paths (`<out>/api/v1/t/demo.json` is
//! `GET /api/v1/t/demo`). A manifest lists the inputs and outputs with
//! their SHA-256; `--check` exports again and compares byte for byte (ids
//! come from a seeded generator, times from the night's clock).

use crate::api::router;
use crate::clock::ReplayClock;
use crate::db::{connect, migrate};
use crate::demo::{night_start, replay, seed, Pace, ReplayStats, DEMO_SLUG};
use crate::ids::{sha256_hex, Ids};
use crate::pgtemp::TempPostgres;
use crate::transport::{Transport, NO_BODY};
use crate::AppState;
use axum::http::Method;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use vigil_contract::*;

/// [D] The export's id seed.
pub const EXPORT_SEED: u64 = 20261112;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub generator: String,
    /// The repository commit the export ran at, as every published manifest
    /// records it (`--check` compares everything but the commit).
    pub commit: String,
    /// How this export was made: the command to run it again.
    pub provenance: Provenance,
    pub api_version: u32,
    /// The Demo tenant's night: when it starts and the recording it replays.
    pub night_start: String,
    pub night_duration_s: f32,
    pub inputs: BTreeMap<String, String>,
    pub replay: ReplayCounts,
    pub outputs: BTreeMap<String, String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Provenance {
    pub command: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayCounts {
    pub uplinks: u32,
    pub batches: u32,
    /// Staff commands sent through the staff API.
    pub staff_actions: u32,
    /// Relayed commands the gateway answered with the room node's recorded outcome.
    pub commands_answered: u32,
    /// Staff commands the room node refused, and why.
    pub refused: Vec<String>,
}

/// The repository commit the export runs at.
fn commit() -> String {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let git = |args: &[&str]| {
        std::process::Command::new("git").arg("-C").arg(&repo).args(args).output().ok().filter(|o| o.status.success())
    };
    let sha = git(&["rev-parse", "--short", "HEAD"]).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
    let dirty = git(&["status", "--porcelain"]).is_some_and(|o| !o.stdout.is_empty());
    match sha {
        Some(s) if dirty => format!("{s}+wip"),
        Some(s) => s,
        None => "unknown".into(),
    }
}

fn err(msg: impl Into<String>) -> std::io::Error {
    std::io::Error::other(msg.into())
}

/// The files of one export: relative path → bytes.
pub struct Export {
    pub files: BTreeMap<String, Vec<u8>>,
    pub stats: ReplayStats,
}

/// Run the export against `wing_path` (the wing recording), `layout_path`
/// (the wing's layout record) and `home_path` (the demo home's commissioned
/// care values), with a private Postgres under `scratch`. The labels are how
/// the manifest names the inputs.
pub async fn export(
    wing_path: &Path,
    wing_label: &str,
    layout_path: &Path,
    layout_label: &str,
    home_path: &Path,
    home_label: &str,
    scratch: &Path,
) -> std::io::Result<Export> {
    let (raw, wing) = crate::demo::read_wing(wing_path).map_err(|e| err(e.to_string()))?;
    // The Demo's commissioning (floor plans, care places) comes from the wing's layout record,
    // its residents' alarm thresholds and the site's dispatch policy from the demo home's file.
    let (layout_raw, record) = crate::demo::read_layout(layout_path).map_err(|e| err(e.to_string()))?;
    let (home_raw, home) = crate::demo::read_home(home_path).map_err(|e| err(e.to_string()))?;
    let pg = TempPostgres::start(scratch).await?;
    let pool = connect(&pg.url).await.map_err(|e| err(format!("connect: {e}")))?;
    migrate(&pool).await.map_err(|e| err(format!("migrate: {e}")))?;
    let start = night_start(&wing);
    let clock = ReplayClock::new(start - chrono::Duration::hours(crate::demo::ONBOARDING_LEAD_H));
    // Its own command key: no room node verifies the export's commands, and no view shows a signature.
    let state = AppState::new(pool.clone(), Arc::new(clock.clone()), Ids::seeded(EXPORT_SEED))
        .with_signer(crate::episodes::CommandSigner::generate().0);
    let api = Transport::InProcess(router(state, &[]));
    let demo = seed(&api, &pool, Some(&clock), &wing, &record, &home).await.map_err(|e| err(format!("seed: {e}")))?;
    let stats = replay(&api, &wing, &demo, Pace::Replay(&clock)).await.map_err(|e| err(format!("replay: {e}")))?;

    // Everything an anonymous reader of the Demo tenant can GET.
    let mut paths: Vec<String> = vec!["/api/v1/me".into(), "/api/v1/tenants".into()];
    let t = format!("/api/v1/t/{DEMO_SLUG}");
    let tenant: TenantView = api.json(Method::GET, &t, &[], NO_BODY).await.map_err(|e| err(e.to_string()))?;
    paths.push(t.clone());
    paths.push(format!("{t}/devices"));
    for s in &tenant.sites {
        paths.push(format!("{t}/sites/{}", s.id));
        paths.push(format!("{t}/sites/{}/events", s.id));
        paths.push(format!("{t}/sites/{}/alarms", s.id));
        paths.push(format!("{t}/sites/{}/commissioning", s.id));
        paths.push(format!("{t}/sites/{}/status", s.id));
        for u in &s.units {
            for a in &u.apartments {
                paths.push(format!("{t}/apartments/{}", a.id));
                if let Some(r) = &a.resident {
                    paths.push(format!("{t}/residents/{}/insights", r.id));
                }
                if let Some(m) = &a.map {
                    paths.push(format!("{t}/maps/{}/document", m.id));
                }
            }
        }
    }
    let mut files = BTreeMap::new();
    for p in &paths {
        let body = api.bytes(Method::GET, p, &[]).await.map_err(|e| err(e.to_string()))?;
        // Re-serialise through serde_json::Value so the bytes are stable and pretty.
        let v: serde_json::Value = serde_json::from_slice(&body).map_err(|e| err(format!("{p}: {e}")))?;
        let mut text = serde_json::to_string_pretty(&v).expect("json");
        text.push('\n');
        files.insert(format!("{}.json", p.trim_start_matches('/')), text.into_bytes());
    }
    let manifest = Manifest {
        generator: format!("vigil_cloud export {}", env!("CARGO_PKG_VERSION")),
        // `git rev-parse --short HEAD` of the repository, "+wip" when the tree has changes.
        commit: commit(),
        provenance: Provenance {
            command: format!(
                "(cd code && cargo run -p vigil-cloud --bin vigil_cloud -- export --wing ../{wing_label} --layout ../{layout_label} --home ../{home_label} --out ../web/public/tenants)"
            ),
        },
        api_version: CLOUD_API_VERSION,
        night_start: crate::clock::rfc3339(start),
        night_duration_s: wing.meta.duration_s,
        inputs: BTreeMap::from([
            (wing_label.to_string(), sha256_hex(&raw)),
            (layout_label.to_string(), sha256_hex(&layout_raw)),
            (home_label.to_string(), sha256_hex(&home_raw)),
        ]),
        replay: ReplayCounts {
            uplinks: stats.uplinks,
            batches: stats.batches,
            staff_actions: stats.staff_actions,
            commands_answered: stats.commands_answered,
            refused: stats.refused.clone(),
        },
        outputs: files.iter().map(|(k, v)| (k.clone(), sha256_hex(v))).collect(),
    };
    let mut text = serde_json::to_string_pretty(&manifest).expect("json");
    text.push('\n');
    files.insert("manifest.json".into(), text.into_bytes());
    pool.close().await;
    drop(pg);
    Ok(Export { files, stats })
}

/// Write the export into `out` (created if missing). Files of an earlier
/// export that this one no longer has are listed, not deleted.
pub fn write(out: &Path, export: &Export) -> std::io::Result<Vec<PathBuf>> {
    for (rel, bytes) in &export.files {
        let p = out.join(rel);
        if let Some(dir) = p.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&p, bytes)?;
    }
    let mut stale = Vec::new();
    let mut stack = vec![out.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(&dir)? {
            let p = e?.path();
            if p.is_dir() {
                stack.push(p);
            } else if let Ok(rel) = p.strip_prefix(out) {
                if !export.files.contains_key(&rel.to_string_lossy().replace('\\', "/")) {
                    stale.push(p);
                }
            }
        }
    }
    Ok(stale)
}

/// Compare `out` with a fresh export: the differences, empty when identical.
pub fn compare(out: &Path, export: &Export) -> Vec<String> {
    // The manifest is compared without the commit it was made at.
    let without_commit = |b: &[u8]| -> Option<serde_json::Value> {
        let mut v: serde_json::Value = serde_json::from_slice(b).ok()?;
        v.as_object_mut()?.remove("commit");
        Some(v)
    };
    let mut diffs = Vec::new();
    for (rel, bytes) in &export.files {
        match std::fs::read(out.join(rel)) {
            Ok(have) if &have == bytes => {}
            Ok(have) if rel == "manifest.json" && without_commit(&have).is_some() && without_commit(&have) == without_commit(bytes) => {}
            Ok(_) => diffs.push(format!("differs: {rel}")),
            Err(_) => diffs.push(format!("missing: {rel}")),
        }
    }
    diffs
}
