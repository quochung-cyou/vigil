//! Database access: the pool, migrations, and transactions bound to one
//! tenant (row-level security sees only that tenant's rows).
//!
//! The same settings serve a local Postgres and Neon's pooled endpoint
//! (PgBouncer in transaction mode): no named prepared statements are
//! cached on a connection (statement cache 0), and every tenant setting is
//! transaction-local (`set_config(..., true)`), so nothing outlives the
//! transaction that a pooler may move between server connections.

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{PgPool, Postgres, Transaction};
use std::str::FromStr;
use uuid::Uuid;

pub type Tx = Transaction<'static, Postgres>;

/// Connections per process: a long-running service [D] 16, one serverless
/// function instance [D] 4.
pub const SERVICE_CONNECTIONS: u32 = 16;
pub const FUNCTION_CONNECTIONS: u32 = 4;

pub fn options(url: &str) -> Result<PgConnectOptions, sqlx::Error> {
    Ok(PgConnectOptions::from_str(url)?.statement_cache_capacity(0).application_name("vigil-cloud"))
}

pub async fn connect(url: &str) -> Result<PgPool, sqlx::Error> {
    connect_with(url, SERVICE_CONNECTIONS).await
}

pub async fn connect_with(url: &str, max_connections: u32) -> Result<PgPool, sqlx::Error> {
    PgPoolOptions::new().max_connections(max_connections).connect_with(options(url)?).await
}

/// A pool that connects on first use (a serverless instance starts without
/// waiting for the database, which may be resuming from suspend).
pub fn connect_lazy(url: &str, max_connections: u32) -> Result<PgPool, sqlx::Error> {
    Ok(PgPoolOptions::new().max_connections(max_connections).connect_lazy_with(options(url)?))
}

/// Apply the schema. sqlx records each applied migration (version and
/// checksum) in `_sqlx_migrations` and takes an advisory lock while it
/// runs, so this is idempotent and safe to run from several places.
pub async fn migrate(pool: &PgPool) -> Result<(), sqlx::migrate::MigrateError> {
    sqlx::migrate!("./migrations").run(pool).await
}

/// Is the connected role bound by row-level security? Superusers and
/// BYPASSRLS roles are not (managed Postgres owners often have BYPASSRLS),
/// so the service must connect as a role that is.
pub async fn bound_by_rls<'e>(db: impl sqlx::PgExecutor<'e>) -> Result<bool, sqlx::Error> {
    let (sup, bypass): (bool, bool) =
        sqlx::query_as("select rolsuper, rolbypassrls from pg_roles where rolname = current_user").fetch_one(db).await?;
    Ok(!sup && !bypass)
}

/// Create (or update) the service's own login role: no superuser, no
/// BYPASSRLS, data access on every table and sequence of the schema, now
/// and for tables later migrations create (run as the schema's owner).
/// `password` must be a generated secret of base64url characters.
pub async fn provision_app_role(pool: &PgPool, role: &str, password: &str) -> Result<(), sqlx::Error> {
    let ident_ok = !role.is_empty() && role.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_');
    let secret_ok = password.len() >= 32 && password.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_');
    if !ident_ok || !secret_ok {
        return Err(sqlx::Error::Protocol("role must be [a-z0-9_]+ and the password a generated base64url secret".into()));
    }
    // DDL takes no bind parameters; both values are checked above to need no quoting.
    // A new role has no superuser, BYPASSRLS, CREATEDB or CREATEROLE unless
    // granted; managed Postgres (Neon) refuses to name those attributes at
    // all without superuser, so only LOGIN and the password are set, and the
    // caller checks the result by connecting as the role (bound_by_rls).
    let statements = [
        format!(
            "do $$ begin if not exists (select 1 from pg_roles where rolname = '{role}') then \
             create role {role} login; end if; end $$"
        ),
        format!("alter role {role} with login password '{password}'"),
        format!("grant usage on schema public to {role}"),
        format!("grant select, insert, update, delete on all tables in schema public to {role}"),
        format!("grant usage, select on all sequences in schema public to {role}"),
        format!("grant execute on all functions in schema public to {role}"),
        format!("alter default privileges in schema public grant select, insert, update, delete on tables to {role}"),
        format!("alter default privileges in schema public grant usage, select on sequences to {role}"),
        format!("alter default privileges in schema public grant execute on functions to {role}"),
    ];
    for s in statements {
        sqlx::raw_sql(&s).execute(pool).await?;
    }
    Ok(())
}

/// A transaction that sees only `tenant`'s rows (and writes only them).
pub async fn tenant_tx(pool: &PgPool, tenant: Uuid) -> Result<Tx, sqlx::Error> {
    let mut tx = pool.begin().await?;
    sqlx::query("select set_config('vigil.tenant', $1, true)")
        .bind(tenant.to_string())
        .execute(&mut *tx)
        .await?;
    Ok(tx)
}

/// Append to the tenant's audit log (inside the caller's tenant transaction).
pub async fn audit(
    tx: &mut Tx,
    id_tenant: Uuid,
    at: chrono::DateTime<chrono::Utc>,
    actor: &str,
    action: &str,
    target: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("insert into audit_log (tenant_id, at, actor, action, target) values ($1, $2, $3, $4, $5)")
        .bind(id_tenant)
        .bind(at)
        .bind(actor)
        .bind(action)
        .bind(target)
        .execute(&mut **tx)
        .await?;
    Ok(())
}
