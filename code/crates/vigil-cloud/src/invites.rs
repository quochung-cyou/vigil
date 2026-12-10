//! Invitations: an admin invites someone by e-mail, who may not have an
//! account yet. The cloud has no mail sender: the admin passes the link on
//! (the staff app shows it to copy, or opens a mail to the address).
//!
//! The token (256 random bits) is shown once, in the reply that creates the
//! invitation; the cloud keeps its SHA-256, like sessions and device
//! credentials. Accepting it, signed in as the invited address or creating
//! that account, makes the person a member with the invited role. An
//! invitation expires after [`INVITE_DAYS`], can be revoked, and a newer
//! one for the same address replaces it.

use crate::api::{admitted, insert_account, join, new_account, resident_for, session_view, uuid, valid_email};
use crate::auth::{access, actor_of, Caller};
use crate::clock::rfc3339;
use crate::db::{audit, tenant_tx};
use crate::error::{ApiError, ApiResult};
use crate::ids::{secret_token, sha256};
use crate::views::{name, parse};
use crate::AppState;
use axum::extract::{Path, State};
use axum::Json;
use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;
use vigil_contract::*;

/// [D] An invitation is valid for a week.
pub const INVITE_DAYS: i64 = 7;
/// [D] Days an invitation is kept after it was used, revoked or expired (`vigil_cloud purge`).
pub const INVITE_KEEP_DAYS: i64 = 30;

#[derive(sqlx::FromRow)]
struct InviteRow {
    id: Uuid,
    tenant_id: Uuid,
    email: String,
    role: String,
    resident_id: Option<Uuid>,
    created_at: DateTime<Utc>,
    expires_at: DateTime<Utc>,
    accepted_at: Option<DateTime<Utc>>,
    revoked_at: Option<DateTime<Utc>>,
}

const COLUMNS: &str = "id, tenant_id, email, role, resident_id, created_at, expires_at, accepted_at, revoked_at";

fn view(r: &InviteRow, token: Option<String>) -> ApiResult<InviteView> {
    Ok(InviteView {
        id: r.id.to_string(),
        email: r.email.clone(),
        role: parse(&r.role)?,
        resident_id: r.resident_id.map(|x| x.to_string()),
        created_at: rfc3339(r.created_at),
        expires_at: rfc3339(r.expires_at),
        accepted_at: r.accepted_at.map(rfc3339),
        revoked_at: r.revoked_at.map(rfc3339),
        token,
    })
}

/// `POST .../invites` (admin).
pub async fn create(
    State(state): State<AppState>,
    caller: Caller,
    Path(tenant): Path<String>,
    Json(r): Json<CreateInviteRequest>,
) -> ApiResult<Json<InviteView>> {
    let acc = access(&state, &caller, &tenant).await?;
    acc.require_admin()?;
    let email = r.email.trim().to_lowercase();
    if !valid_email(&email) {
        return Err(ApiError::bad_request("a valid e-mail address"));
    }
    let resident = resident_for(r.role, r.resident_id.as_deref())?;
    let now = state.clock.now();
    let mut tx = tenant_tx(&state.pool, acc.tenant).await?;
    admitted(&mut tx, resident).await?;
    let member: bool = sqlx::query_scalar(
        "select exists (select 1 from memberships m join accounts a on a.id = m.account_id where m.tenant_id = $1 and a.email = $2)",
    )
    .bind(acc.tenant)
    .bind(&email)
    .fetch_one(&mut *tx)
    .await?;
    if member {
        return Err(ApiError::conflict("already a member of this organisation"));
    }
    // A newer invitation replaces an open one for the same address.
    sqlx::query(
        "update invites set revoked_at = $3 where tenant_id = $1 and email = $2 and accepted_at is null and revoked_at is null",
    )
    .bind(acc.tenant)
    .bind(&email)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    let token = secret_token();
    let row = sqlx::query_as::<_, InviteRow>(&format!(
        "insert into invites (id, tenant_id, email, role, resident_id, token_sha256, created_by, created_at, expires_at) \
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9) returning {COLUMNS}"
    ))
    .bind(state.ids.uuid())
    .bind(acc.tenant)
    .bind(&email)
    .bind(name(&r.role))
    .bind(resident)
    .bind(&sha256(token.as_bytes())[..])
    .bind(acc.actor())
    .bind(now)
    .bind(now + Duration::days(INVITE_DAYS))
    .fetch_one(&mut *tx)
    .await?;
    // The audit log is pseudonymous: the invitation's id, not the address.
    audit(&mut tx, acc.tenant, now, &acc.actor(), "invite.create", &format!("invite:{} as {}", row.id, row.role)).await?;
    tx.commit().await?;
    Ok(Json(view(&row, Some(token))?))
}

/// `GET .../invites` (admin): every invitation, newest first, without tokens.
pub async fn list(State(state): State<AppState>, caller: Caller, Path(tenant): Path<String>) -> ApiResult<Json<Vec<InviteView>>> {
    let acc = access(&state, &caller, &tenant).await?;
    acc.require_admin()?;
    let rows = sqlx::query_as::<_, InviteRow>(&format!("select {COLUMNS} from invites where tenant_id = $1 order by created_at desc, id"))
        .bind(acc.tenant)
        .fetch_all(&state.pool)
        .await?;
    Ok(Json(rows.iter().map(|r| view(r, None)).collect::<ApiResult<_>>()?))
}

/// `POST .../invites/{id}/revoke` (admin).
pub async fn revoke(
    State(state): State<AppState>,
    caller: Caller,
    Path((tenant, id)): Path<(String, String)>,
) -> ApiResult<Json<InviteView>> {
    let acc = access(&state, &caller, &tenant).await?;
    acc.require_admin()?;
    let id = uuid(&id, "invitation")?;
    let now = state.clock.now();
    let mut tx = tenant_tx(&state.pool, acc.tenant).await?;
    let row = sqlx::query_as::<_, InviteRow>(&format!("select {COLUMNS} from invites where id = $1 and tenant_id = $2 for update"))
        .bind(id)
        .bind(acc.tenant)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| ApiError::not_found("invitation"))?;
    if row.accepted_at.is_some() {
        return Err(ApiError::conflict("this invitation was accepted: remove the member instead"));
    }
    let row = if row.revoked_at.is_none() {
        let r = sqlx::query_as::<_, InviteRow>(&format!("update invites set revoked_at = $2 where id = $1 returning {COLUMNS}"))
            .bind(id)
            .bind(now)
            .fetch_one(&mut *tx)
            .await?;
        audit(&mut tx, acc.tenant, now, &acc.actor(), "invite.revoke", &format!("invite:{id}")).await?;
        r
    } else {
        row
    };
    tx.commit().await?;
    Ok(Json(view(&row, None)?))
}

/// An open invitation by its token: neither accepted, revoked nor expired.
async fn open(state: &AppState, token: &str, now: DateTime<Utc>) -> ApiResult<InviteRow> {
    sqlx::query_as::<_, InviteRow>(&format!(
        "select {COLUMNS} from invites where token_sha256 = $1 and accepted_at is null and revoked_at is null and expires_at > $2"
    ))
    .bind(&sha256(token.as_bytes())[..])
    .bind(now)
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(|| ApiError::not_found("invitation (it may have been used, revoked or expired)"))
}

/// `GET /api/v1/invites/{token}` (no sign-in).
pub async fn info(State(state): State<AppState>, Path(token): Path<String>) -> ApiResult<Json<InviteInfo>> {
    let inv = open(&state, &token, state.clock.now()).await?;
    let (tenant_name, tenant_slug): (String, String) = sqlx::query_as("select name, slug from tenants where id = $1")
        .bind(inv.tenant_id)
        .fetch_one(&state.pool)
        .await?;
    Ok(Json(InviteInfo { tenant_name, tenant_slug, email: inv.email, role: parse(&inv.role)?, expires_at: rfc3339(inv.expires_at) }))
}

/// `POST /api/v1/invites/{token}/accept`: signed in as the invited address
/// (an empty body), or creating that account (`displayName`, `password`).
pub async fn accept(
    State(state): State<AppState>,
    caller: Caller,
    Path(token): Path<String>,
    body: Option<Json<AcceptInviteRequest>>,
) -> ApiResult<Json<SessionView>> {
    let r = body.map(|Json(r)| r).unwrap_or_default();
    let now = state.clock.now();
    let inv = open(&state, &token, now).await?;
    let (account, new) = match (&caller.account, r.display_name, r.password) {
        (Some(a), None, None) if a.email == inv.email => (a.clone(), None),
        (Some(_), None, None) => {
            return Err(ApiError::forbidden(format!("this invitation is for {}: sign in with that address", inv.email)))
        }
        (Some(_), _, _) => return Err(ApiError::bad_request("signed in: accept with an empty body")),
        (None, Some(display_name), Some(password)) => {
            let (a, hash) = new_account(&state, &inv.email, password, &display_name).await?;
            (a, Some(hash))
        }
        (None, _, _) => {
            return Err(ApiError::unauthorized(format!("sign in as {}, or give a display name and a password", inv.email)))
        }
    };
    let role: MemberRole = parse(&inv.role)?;
    let mut tx = tenant_tx(&state.pool, inv.tenant_id).await?;
    let actor = actor_of(account.id);
    // Used once: whoever accepts first in a race wins.
    let claimed = sqlx::query(
        "update invites set accepted_at = $2, accepted_by = $3 \
         where id = $1 and accepted_at is null and revoked_at is null and expires_at > $2",
    )
    .bind(inv.id)
    .bind(now)
    .bind(&actor)
    .execute(&mut *tx)
    .await?;
    if claimed.rows_affected() != 1 {
        return Err(ApiError::not_found("invitation (it may have been used, revoked or expired)"));
    }
    if let Some(hash) = &new {
        insert_account(&mut *tx, &account, hash, now).await.map_err(|e| match e.status {
            axum::http::StatusCode::CONFLICT => ApiError::conflict("an account with this e-mail exists: sign in, then accept"),
            _ => e,
        })?;
    }
    admitted(&mut tx, inv.resident_id).await?;
    join(&state, &mut tx, inv.tenant_id, account.id, role, inv.resident_id, &actor, None, now).await?;
    tx.commit().await?;
    Ok(Json(session_view(&state, account).await?))
}
