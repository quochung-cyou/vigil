//! Vigil Cloud as one Vercel Function. vercel.json rewrites every
//! `/api/v1/*` and `/device/v1/*` request here; the service's own router
//! (vigil_cloud::api::router) handles it, exactly as `vigil_cloud serve`
//! does locally.
//!
//! - The service connects as its own role, VIGIL_DATABASE_URL (Neon's pooled
//!   endpoint; `vigil_cloud app-role` creates it), not as the database
//!   owner: Neon's owner role bypasses row-level security, and the router
//!   refuses every request while the connected role does (api::guard_rls).
//!   The pool connects lazily (a suspended Neon compute wakes on the first
//!   query) and keeps at most four connections per instance.
//! - Migrations are not run here: tools/deploy_web.sh runs them once per
//!   deploy against the unpooled endpoint, before the new function is live.
//! - Locally the same binary serves HTTP on 127.0.0.1:$VERCEL_DEV_PORT
//!   (default 3000) when no Vercel bridge is present (vercel_runtime::run).

use std::sync::Arc;
use tower::ServiceBuilder;
use vercel_runtime::axum::VercelLayer;
use vigil_cloud::api::{guard_rls, router};
use vigil_cloud::clock::SystemClock;
use vigil_cloud::db::{connect_lazy, FUNCTION_CONNECTIONS};
use vigil_cloud::episodes::CommandSigner;
use vigil_cloud::ids::Ids;

#[tokio::main]
async fn main() -> Result<(), vercel_runtime::Error> {
    let url = std::env::var("VIGIL_DATABASE_URL")
        .or_else(|_| std::env::var("DATABASE_URL"))
        .map_err(|_| "neither VIGIL_DATABASE_URL nor DATABASE_URL is set for this function")?;
    let pool = connect_lazy(&url, FUNCTION_CONNECTIONS)?;
    let mut state = vigil_cloud::AppState::new(pool.clone(), Arc::new(SystemClock), Ids::Random);
    // Staff actions are signed commands for the room nodes; without the key they answer 503.
    if let Some(signer) = CommandSigner::from_env()? {
        state = state.with_signer(signer);
    }
    // The dashboard is served from the same deployment (same origin): no CORS origins.
    let app = ServiceBuilder::new().layer(VercelLayer::new()).service(guard_rls(router(state, &[]), pool));
    vercel_runtime::run(app).await
}
