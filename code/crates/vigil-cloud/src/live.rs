//! The change feed: every change a dashboard shows (events, alarms,
//! devices, breathing) is written, in the transaction that made it, to the
//! tenant's feed; dashboards poll `GET .../changes?after=<cursor>`.
//!
//! Why polling and not a held-open stream: on serverless hosting (Vercel
//! Functions) requests run on many instances that share nothing but the
//! database, and a function has a maximum duration, so an in-process
//! broadcast cannot reach a dashboard connected to another instance and a
//! stream must end anyway. A feed in Postgres works the same on one local
//! process and on any number of instances, and each poll is one short
//! query (304 Not Modified when nothing changed).

use crate::db::Tx;
use crate::error::ApiResult;
use chrono::{DateTime, Utc};
use uuid::Uuid;
use vigil_contract::LiveMessage;

/// Changes returned per poll [D]; a client further behind polls again at once.
pub const MAX_CHANGES_PER_POLL: i64 = 500;
/// Feed entries are kept for one day [D]; a client further behind reloads its views.
pub const FEED_RETENTION_H: i64 = 24;

/// Append `message` to `tenant`'s feed inside `tx`; returns its sequence number.
pub async fn record(
    tx: &mut Tx,
    tenant: Uuid,
    resident: Option<Uuid>,
    at: DateTime<Utc>,
    message: &LiveMessage,
) -> ApiResult<i64> {
    let seq: i64 = sqlx::query_scalar(
        "insert into change_counters (tenant_id, seq) values ($1, 1) \
         on conflict (tenant_id) do update set seq = change_counters.seq + 1 returning seq",
    )
    .bind(tenant)
    .fetch_one(&mut **tx)
    .await?;
    sqlx::query("insert into changes (tenant_id, seq, resident_id, at, message) values ($1, $2, $3, $4, $5)")
        .bind(tenant)
        .bind(seq)
        .bind(resident)
        .bind(at)
        .bind(serde_json::to_value(message)?)
        .execute(&mut **tx)
        .await?;
    Ok(seq)
}
