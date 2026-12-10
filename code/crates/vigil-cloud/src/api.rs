//! The HTTP API: the dashboard's routes and the device protocol's, in one
//! router. Paths are listed in [`router`]; every tenant route is
//! `/api/v1/t/{tenant}/...` with the tenant's slug.

use crate::auth::{
    access, actor_of, end_session, hash_secret_async, new_session, verify_secret_async, Access,
    Caller,
    MIN_PASSWORD_CHARS,
};
use crate::clock::rfc3339;
use crate::db::{audit, tenant_tx};
use crate::device::{self, insert_map};
use crate::episodes::StaffAction;
use crate::error::{ApiError, ApiResult};
use crate::ids::normalise_claim_code;
use crate::live::record;
use crate::views::{
    alarm_view, device_view, episodes_where, event_view, load_org, map_view, name, parse, resident_view, BreathingRow, DeviceRow,
    EvRow, MapRow, Org, People, ResidentRow, ZoneRow, EVENT_COLUMNS, MAP_COLUMNS,
};
use crate::AppState;
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use sqlx::Row;
use tower_http::cors::{AllowOrigin, CorsLayer};
use tower_http::limit::RequestBodyLimitLayer;
use uuid::Uuid;
use vigil_contract::*;

/// Failed claim attempts per serial before the device must be unlocked by
/// support [D] (the code has 80 bits; the limit stops online guessing).
pub const MAX_FAILED_CLAIMS: i32 = 5;
/// Apartments per request [D].
pub const MAX_APARTMENTS_PER_REQUEST: usize = 200;
/// Events returned per site listing, newest kept [D].
pub const MAX_EVENTS_LISTED: i64 = 5000;

pub fn router(state: AppState, cors_origins: &[String]) -> Router {
    let api = Router::new()
        .route("/api/v1/health", get(health))
        .route("/api/v1/auth/register", post(register))
        .route("/api/v1/auth/login", post(login))
        .route("/api/v1/auth/logout", post(logout))
        .route("/api/v1/me", get(me).delete(erase_me))
        .route("/api/v1/tenants", get(list_tenants).post(create_tenant))
        .route("/api/v1/t/{tenant}", get(tenant_view).delete(erase_tenant))
        .route("/api/v1/t/{tenant}/members", get(list_members).post(add_member))
        .route("/api/v1/t/{tenant}/invites", get(crate::invites::list).post(crate::invites::create))
        .route("/api/v1/t/{tenant}/invites/{id}/revoke", post(crate::invites::revoke))
        .route("/api/v1/invites/{token}", get(crate::invites::info))
        .route("/api/v1/invites/{token}/accept", post(crate::invites::accept))
        .route("/api/v1/t/{tenant}/sites", post(create_site))
        .route("/api/v1/t/{tenant}/sites/{site}", get(site_view).patch(update_site))
        .route("/api/v1/t/{tenant}/sites/{site}/units", post(create_unit))
        .route("/api/v1/t/{tenant}/sites/{site}/events", get(site_events))
        .route("/api/v1/t/{tenant}/sites/{site}/alarms", get(site_alarms))
        .route("/api/v1/t/{tenant}/sites/{site}/commissioning", get(commissioning_view).post(submit_item))
        .route("/api/v1/t/{tenant}/commissioning/{item}/sign-off", post(sign_off_item))
        .route("/api/v1/t/{tenant}/sites/{site}/status", get(site_status))
        .route("/api/v1/t/{tenant}/residents/{res}/insights", get(resident_insights))
        // Suggestion ids contain "/": clients percent-encode them in the path.
        .route("/api/v1/t/{tenant}/suggestions/{id}/decision", post(decide_suggestion))
        .route("/api/v1/t/{tenant}/units/{unit}/apartments", post(create_apartments))
        .route("/api/v1/t/{tenant}/apartments/{apt}", get(apartment_timeline))
        .route("/api/v1/t/{tenant}/apartments/{apt}/resident", post(admit_resident))
        .route("/api/v1/t/{tenant}/apartments/{apt}/maps", post(import_floor_plan))
        .route("/api/v1/t/{tenant}/residents/{res}/discharge", post(discharge_resident))
        .route("/api/v1/t/{tenant}/maps/{map}/document", get(map_document))
        .route("/api/v1/t/{tenant}/maps/{map}/confirm", post(confirm_map))
        .route("/api/v1/t/{tenant}/maps/{map}/zones", post(crate::zones::add))
        .route("/api/v1/t/{tenant}/maps/{map}/zones/{zone}", patch(crate::zones::edit))
        .route("/api/v1/t/{tenant}/devices", get(list_devices))
        .route("/api/v1/t/{tenant}/devices/claim", post(claim_device))
        .route("/api/v1/t/{tenant}/devices/{dev}/retire", post(retire_device))
        .route("/api/v1/t/{tenant}/alarms/{alarm}/ack", post(ack_alarm))
        .route("/api/v1/t/{tenant}/alarms/{alarm}/arrive", post(arrive_alarm))
        .route("/api/v1/t/{tenant}/alarms/{alarm}/resolve", post(resolve_alarm))
        .route("/api/v1/t/{tenant}/family", get(family_view))
        .route("/api/v1/t/{tenant}/audit", get(audit_log))
        .route("/api/v1/t/{tenant}/changes", get(changes))
        .route("/device/v1/bootstrap", post(device::bootstrap))
        .route("/device/v1/uplink", post(device::uplink))
        .route("/device/v1/maps", post(device::upload_map))
        .route("/device/v1/map", get(device::current_map))
        .layer(RequestBodyLimitLayer::new(device::MAX_MAP_BYTES + (64 << 10)))
        .with_state(state);
    if cors_origins.is_empty() {
        return api;
    }
    let origins: Vec<HeaderValue> = cors_origins.iter().filter_map(|o| o.parse().ok()).collect();
    api.layer(
        CorsLayer::new()
            .allow_origin(AllowOrigin::list(origins))
            .allow_methods([Method::GET, Method::POST, Method::PATCH, Method::DELETE])
            .allow_headers([header::AUTHORIZATION, header::CONTENT_TYPE]),
    )
}

/// Refuse every request while the service's database role is not bound by
/// row-level security (a superuser or BYPASSRLS role would see every
/// tenant). Checked once, on the first request; a failed check is retried.
pub fn guard_rls(router: Router, pool: sqlx::PgPool) -> Router {
    let checked: std::sync::Arc<tokio::sync::OnceCell<bool>> = std::sync::Arc::new(tokio::sync::OnceCell::new());
    router.layer(axum::middleware::from_fn(move |req: axum::extract::Request, next: axum::middleware::Next| {
        let pool = pool.clone();
        let checked = checked.clone();
        async move {
            let bound = match checked.get_or_try_init(|| crate::db::bound_by_rls(&pool)).await {
                Ok(b) => *b,
                Err(e) => return ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "database", format!("database: {e}")).into_response(),
            };
            if !bound {
                return ApiError::new(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "unsafe_database_role",
                    "the service's database role bypasses row-level security; it serves nothing until it runs as its own role (vigil_cloud app-role)",
                )
                .into_response();
            }
            next.run(req).await
        }
    }))
}

pub(crate) fn uuid(s: &str, what: &str) -> ApiResult<Uuid> {
    Uuid::parse_str(s).map_err(|_| ApiError::not_found(what))
}

pub(crate) fn trimmed(s: &str, what: &str, max: usize) -> ApiResult<String> {
    let t = s.trim();
    if t.is_empty() || t.chars().count() > max {
        return Err(ApiError::bad_request(format!("{what}: 1-{max} characters")));
    }
    Ok(t.to_string())
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Health {
    ok: bool,
    api_version: u32,
}

async fn health() -> Json<Health> {
    Json(Health { ok: true, api_version: CLOUD_API_VERSION })
}

// ---- accounts -------------------------------------------------------------

pub(crate) fn valid_email(e: &str) -> bool {
    let at = e.find('@');
    e.len() <= 254 && at.is_some_and(|i| i > 0 && i < e.len() - 3 && e[i + 1..].contains('.')) && !e.contains(char::is_whitespace)
}

async fn me_view(state: &AppState, account: Option<&crate::auth::Account>) -> ApiResult<MeView> {
    let Some(a) = account else {
        return Ok(MeView { account: None, memberships: Vec::new() });
    };
    let rows = sqlx::query(
        "select t.id, t.slug, t.name, m.role, m.resident_id from memberships m join tenants t on t.id = m.tenant_id \
         where m.account_id = $1 order by t.name",
    )
    .bind(a.id)
    .fetch_all(&state.pool)
    .await?;
    Ok(MeView {
        account: Some(AccountView { id: a.id.to_string(), email: a.email.clone() }),
        memberships: rows
            .iter()
            .map(|r| {
                Ok(MembershipView {
                    tenant_id: r.get::<Uuid, _>("id").to_string(),
                    tenant_slug: r.get("slug"),
                    tenant_name: r.get("name"),
                    role: parse(r.get::<String, _>("role").as_str())?,
                    resident_id: r.get::<Option<Uuid>, _>("resident_id").map(|x| x.to_string()),
                })
            })
            .collect::<ApiResult<_>>()?,
    })
}

pub(crate) async fn session_view(state: &AppState, account: crate::auth::Account) -> ApiResult<SessionView> {
    let (token, expires) = new_session(state, account.id).await?;
    Ok(SessionView { token, expires_at: rfc3339(expires), me: me_view(state, Some(&account)).await? })
}

/// A new account's fields, checked (the e-mail, a long enough password, a
/// display name); the password hashed. Stored with [`insert_account`].
pub(crate) async fn new_account(
    state: &AppState,
    email: &str,
    password: String,
    display_name: &str,
) -> ApiResult<(crate::auth::Account, String)> {
    let email = email.trim().to_lowercase();
    if !valid_email(&email) {
        return Err(ApiError::bad_request("a valid e-mail address"));
    }
    if password.chars().count() < MIN_PASSWORD_CHARS {
        return Err(ApiError::bad_request(format!("a password of at least {MIN_PASSWORD_CHARS} characters")));
    }
    let display_name = trimmed(display_name, "display name", 80)?;
    let hash = hash_secret_async(password).await;
    Ok((crate::auth::Account { id: state.ids.uuid(), email, display_name }, hash))
}

pub(crate) async fn insert_account<'e>(
    db: impl sqlx::PgExecutor<'e>,
    a: &crate::auth::Account,
    hash: &str,
    now: chrono::DateTime<chrono::Utc>,
) -> ApiResult<()> {
    sqlx::query("insert into accounts (id, email, display_name, password_hash, created_at) values ($1, $2, $3, $4, $5)")
        .bind(a.id)
        .bind(&a.email)
        .bind(&a.display_name)
        .bind(hash)
        .bind(now)
        .execute(db)
        .await
        .map_err(|e| match ApiError::from(e) {
            c if c.status == StatusCode::CONFLICT => ApiError::conflict("an account with this e-mail exists"),
            other => other,
        })?;
    Ok(())
}

async fn register(State(state): State<AppState>, Json(r): Json<RegisterRequest>) -> ApiResult<Json<SessionView>> {
    let (account, hash) = new_account(&state, &r.email, r.password, &r.display_name).await?;
    insert_account(&state.pool, &account, &hash, state.clock.now()).await?;
    Ok(Json(session_view(&state, account).await?))
}

/// A fixed Argon2id hash verified when the e-mail is unknown, so a wrong
/// e-mail and a wrong password take the same time.
const DUMMY_HASH: &str = "$argon2id$v=19$m=19456,t=2,p=1$c29tZXNhbHRzb21lc2FsdA$Mg5Y9q2lBnRG9vYyPtcmAg9xGLnMX6eB9x2SNEhW8Yw";

async fn login(State(state): State<AppState>, Json(r): Json<LoginRequest>) -> ApiResult<Json<SessionView>> {
    let email = r.email.trim().to_lowercase();
    let row = sqlx::query("select id, email, display_name, password_hash from accounts where email = $1")
        .bind(&email)
        .fetch_optional(&state.pool)
        .await?;
    let hash = row.as_ref().map_or(DUMMY_HASH.to_string(), |r| r.get("password_hash"));
    let ok = verify_secret_async(hash, r.password).await;
    match (row, ok) {
        (Some(row), true) => {
            let account =
                crate::auth::Account { id: row.get("id"), email: row.get("email"), display_name: row.get("display_name") };
            Ok(Json(session_view(&state, account).await?))
        }
        _ => Err(ApiError::unauthorized("wrong e-mail or password")),
    }
}

async fn logout(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<StatusCode> {
    if let Some(token) = crate::auth::bearer(&headers) {
        end_session(&state, token).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn me(State(state): State<AppState>, caller: Caller) -> ApiResult<Json<MeView>> {
    Ok(Json(me_view(&state, caller.account.as_ref()).await?))
}

// ---- erasure (GDPR) ---------------------------------------------------------

/// `DELETE /api/v1/me`: the signed-in account erases itself: its sessions,
/// its memberships and the account (email, name, password hash). What it did
/// stays in each organisation's records under `account:<id>` only, shown as
/// "former member". An organisation's last admin must add another admin or
/// erase the organisation first, so no organisation is left without one.
async fn erase_me(State(state): State<AppState>, caller: Caller) -> ApiResult<StatusCode> {
    let account = caller.account.ok_or_else(|| ApiError::unauthorized("sign in to erase your account"))?;
    let now = state.clock.now();
    let mut tx = state.pool.begin().await?;
    let last: Vec<String> = sqlx::query_scalar(
        "select t.slug from memberships m join tenants t on t.id = m.tenant_id \
         where m.account_id = $1 and m.role = 'Admin' and not exists \
           (select 1 from memberships o where o.tenant_id = m.tenant_id and o.role = 'Admin' and o.account_id <> $1) \
         order by t.slug",
    )
    .bind(account.id)
    .fetch_all(&mut *tx)
    .await?;
    if !last.is_empty() {
        return Err(ApiError::conflict(format!(
            "you are the last admin of {}: add another admin or erase the organisation first",
            last.join(", ")
        )));
    }
    let tenants: Vec<Uuid> = sqlx::query_scalar("select tenant_id from memberships where account_id = $1")
        .bind(account.id)
        .fetch_all(&mut *tx)
        .await?;
    let who = actor_of(account.id);
    for t in tenants {
        // Each organisation's audit log says a member left, under the pseudonymous id.
        sqlx::query("select set_config('vigil.tenant', $1, true)").bind(t.to_string()).execute(&mut *tx).await?;
        audit(&mut tx, t, now, &who, "member.erased", &who).await?;
    }
    sqlx::query("delete from accounts where id = $1").bind(account.id).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `DELETE /api/v1/t/{tenant}`: an admin erases the organisation and all it
/// holds. Every tenant table cascades from `tenants` (the audit log too: the
/// one delete its append-only trigger allows, under `vigil.tenant_delete`),
/// and so do its memberships. Its devices go back to the factory state:
/// unclaimed, credential revoked, claimable again from their label.
async fn erase_tenant(State(state): State<AppState>, caller: Caller, Path(tenant): Path<String>) -> ApiResult<StatusCode> {
    let acc = access(&state, &caller, &tenant).await?;
    acc.require_admin()?;
    if acc.demo {
        return Err(ApiError::forbidden("the Demo organisation is replaced by its replay, not erased"));
    }
    let mut tx = state.pool.begin().await?;
    sqlx::query(
        "update device_registry set tenant_id = null, device_id = null, credential_sha256 = null, \
         credential_issued_at = null, failed_claims = 0 where tenant_id = $1",
    )
    .bind(acc.tenant)
    .execute(&mut *tx)
    .await?;
    sqlx::query("select set_config('vigil.tenant_delete', 'on', true)").execute(&mut *tx).await?;
    let gone = sqlx::query("delete from tenants where id = $1").bind(acc.tenant).execute(&mut *tx).await?.rows_affected();
    if gone != 1 {
        return Err(ApiError::not_found("organisation"));
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---- tenants --------------------------------------------------------------

async fn org(state: &AppState, acc: &Access) -> ApiResult<Org> {
    let mut tx = tenant_tx(&state.pool, acc.tenant).await?;
    let org = load_org(&mut tx, state.clock.now()).await?;
    tx.commit().await?;
    Ok(org)
}

fn tenant_of(acc: &Access, org: &Org) -> ApiResult<TenantView> {
    Ok(TenantView {
        id: acc.tenant.to_string(),
        slug: acc.slug.clone(),
        name: acc.name.clone(),
        demo: acc.demo,
        role: acc.role,
        counts: org.counts(None),
        sites: org.sites.iter().map(|s| org.site_view(s)).collect::<ApiResult<_>>()?,
    })
}

async fn list_tenants(State(state): State<AppState>, caller: Caller) -> ApiResult<Json<Vec<TenantView>>> {
    let slugs: Vec<String> = match &caller.account {
        Some(a) => sqlx::query_scalar(
            "select t.slug from tenants t left join memberships m on m.tenant_id = t.id and m.account_id = $1 \
             where t.demo or m.account_id is not null order by t.demo desc, t.name",
        )
        .bind(a.id)
        .fetch_all(&state.pool)
        .await?,
        None => sqlx::query_scalar("select slug from tenants where demo order by name").fetch_all(&state.pool).await?,
    };
    let mut out = Vec::new();
    for slug in slugs {
        let acc = access(&state, &caller, &slug).await?;
        if acc.role == Some(MemberRole::Family) {
            out.push(TenantView {
                id: acc.tenant.to_string(),
                slug: acc.slug.clone(),
                name: acc.name.clone(),
                demo: acc.demo,
                role: acc.role,
                counts: Counts::default(),
                sites: Vec::new(),
            });
            continue;
        }
        let org = org(&state, &acc).await?;
        out.push(tenant_of(&acc, &org)?);
    }
    Ok(Json(out))
}

fn valid_slug(s: &str) -> bool {
    let b = s.as_bytes();
    (1..=40).contains(&b.len())
        && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
        && b[0] != b'-'
        && b[b.len() - 1] != b'-'
}

async fn create_tenant(
    State(state): State<AppState>,
    caller: Caller,
    Json(r): Json<CreateTenantRequest>,
) -> ApiResult<Json<TenantView>> {
    let account = caller.require_account()?.clone();
    let name = trimmed(&r.name, "name", 120)?;
    let slug = r.slug.trim().to_string();
    if !valid_slug(&slug) {
        return Err(ApiError::bad_request("slug: 1-40 of a-z, 0-9 and '-', not starting or ending with '-'"));
    }
    let id = state.ids.uuid();
    let now = state.clock.now();
    let mut tx = state.pool.begin().await?;
    sqlx::query("insert into tenants (id, slug, name, created_at) values ($1, $2, $3, $4)")
        .bind(id)
        .bind(&slug)
        .bind(&name)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|e| match ApiError::from(e) {
            c if c.status == StatusCode::CONFLICT => ApiError::conflict("this address is taken; choose another slug"),
            other => other,
        })?;
    sqlx::query("insert into memberships (tenant_id, account_id, role, created_at) values ($1, $2, 'Admin', $3)")
        .bind(id)
        .bind(account.id)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    sqlx::query("select set_config('vigil.tenant', $1, true)").bind(id.to_string()).execute(&mut *tx).await?;
    let mut tx: crate::db::Tx = tx;
    audit(&mut tx, id, now, &actor_of(account.id), "tenant.create", &slug).await?;
    tx.commit().await?;
    let acc = access(&state, &caller, &slug).await?;
    let org = org(&state, &acc).await?;
    Ok(Json(tenant_of(&acc, &org)?))
}

async fn tenant_view(
    State(state): State<AppState>,
    caller: Caller,
    Path(tenant): Path<String>,
) -> ApiResult<Json<TenantView>> {
    let acc = access(&state, &caller, &tenant).await?;
    acc.require_reader()?;
    let org = org(&state, &acc).await?;
    Ok(Json(tenant_of(&acc, &org)?))
}

async fn list_members(
    State(state): State<AppState>,
    caller: Caller,
    Path(tenant): Path<String>,
) -> ApiResult<Json<Vec<MemberView>>> {
    let acc = access(&state, &caller, &tenant).await?;
    acc.require_admin()?;
    let rows = sqlx::query(
        "select a.id, a.email, a.display_name, m.role, m.resident_id from memberships m join accounts a on a.id = m.account_id \
         where m.tenant_id = $1 order by m.role, a.display_name",
    )
    .bind(acc.tenant)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(
        rows.iter()
            .map(|r| {
                Ok(MemberView {
                    account_id: r.get::<Uuid, _>("id").to_string(),
                    email: r.get("email"),
                    display_name: r.get("display_name"),
                    role: parse(r.get::<String, _>("role").as_str())?,
                    resident_id: r.get::<Option<Uuid>, _>("resident_id").map(|x| x.to_string()),
                })
            })
            .collect::<ApiResult<_>>()?,
    ))
}

async fn add_member(
    State(state): State<AppState>,
    caller: Caller,
    Path(tenant): Path<String>,
    Json(r): Json<AddMemberRequest>,
) -> ApiResult<Json<MemberView>> {
    let acc = access(&state, &caller, &tenant).await?;
    acc.require_admin()?;
    let email = r.email.trim().to_lowercase();
    let account = sqlx::query("select id, email, display_name from accounts where email = $1")
        .bind(&email)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(|| ApiError::not_found("account (they register first)"))?;
    let resident = resident_for(r.role, r.resident_id.as_deref())?;
    let now = state.clock.now();
    let mut tx = tenant_tx(&state.pool, acc.tenant).await?;
    admitted(&mut tx, resident).await?;
    let account_id: Uuid = account.get("id");
    let sign = may_sign(&acc, DataCategory::StaffApp).then(|| acc.actor());
    join(&state, &mut tx, acc.tenant, account_id, r.role, resident, &acc.actor(), sign.as_deref(), now).await?;
    tx.commit().await?;
    Ok(Json(MemberView {
        account_id: account_id.to_string(),
        email,
        display_name: account.get("display_name"),
        role: r.role,
        resident_id: resident.map(|x| x.to_string()),
    }))
}

/// A family member is tied to one resident; nobody else is.
pub(crate) fn resident_for(role: MemberRole, resident: Option<&str>) -> ApiResult<Option<Uuid>> {
    match (role, resident) {
        (MemberRole::Family, Some(id)) => Ok(Some(uuid(id, "resident")?)),
        (MemberRole::Family, None) => Err(ApiError::bad_request("a family member needs their resident")),
        (_, Some(_)) => Err(ApiError::bad_request("only family members are tied to a resident")),
        _ => Ok(None),
    }
}

/// The resident, if any, is admitted (in the transaction's tenant).
pub(crate) async fn admitted(tx: &mut crate::db::Tx, resident: Option<Uuid>) -> ApiResult<()> {
    if let Some(res) = resident {
        let found: Option<Uuid> = sqlx::query_scalar("select id from residents where id = $1 and discharged_at is null")
            .bind(res)
            .fetch_optional(&mut **tx)
            .await?;
        found.ok_or_else(|| ApiError::not_found("resident"))?;
    }
    Ok(())
}

/// The roles enrolled in the staff app: the care staff who receive and
/// answer calls on shift (an admin may answer one too).
pub const STAFF_APP_ROLES: [MemberRole; 2] = [MemberRole::Nurse, MemberRole::Carer];

/// Make `account` a member of `tenant` (added by an admin, or by accepting
/// an invitation), audited by `actor`; a new carer or nurse re-collects the
/// staff app's enrolment (signed off by `sign`, if that actor may).
#[allow(clippy::too_many_arguments)]
pub(crate) async fn join(
    state: &AppState,
    tx: &mut crate::db::Tx,
    tenant: Uuid,
    account: Uuid,
    role: MemberRole,
    resident: Option<Uuid>,
    actor: &str,
    sign: Option<&str>,
    now: chrono::DateTime<chrono::Utc>,
) -> ApiResult<()> {
    sqlx::query("insert into memberships (tenant_id, account_id, role, resident_id, created_at) values ($1, $2, $3, $4, $5)")
        .bind(tenant)
        .bind(account)
        .bind(name(&role))
        .bind(resident)
        .bind(now)
        .execute(&mut **tx)
        .await
        .map_err(|e| match ApiError::from(e) {
            c if c.status == StatusCode::CONFLICT => ApiError::conflict("already a member of this organisation"),
            other => other,
        })?;
    audit(tx, tenant, now, actor, "member.add", &format!("{} as {}", actor_of(account), name(&role))).await?;
    if STAFF_APP_ROLES.contains(&role) {
        let roles: Vec<String> = STAFF_APP_ROLES.iter().map(name).collect();
        let carers: Vec<String> = sqlx::query_scalar(
            "select a.email from memberships m join accounts a on a.id = m.account_id \
             where m.tenant_id = $1 and m.role = any($2) order by a.email",
        )
        .bind(tenant)
        .bind(&roles)
        .fetch_all(&mut **tx)
        .await?;
        let sites: Vec<Uuid> = sqlx::query_scalar("select id from sites").fetch_all(&mut **tx).await?;
        for s in sites {
            let value = serde_json::json!({ "carers": carers });
            crate::commissioning::upsert(tx, state.ids.uuid(), tenant, s, DataCategory::StaffApp, &s.to_string(), &value, actor, sign, now)
                .await?;
        }
    }
    Ok(())
}

// ---- sites, units, apartments --------------------------------------------

fn valid_timezone(tz: &str) -> bool {
    // IANA zone names: "UTC" or Area/Location[/Sub] of letters, digits, '_', '-', '+'.
    tz.len() <= 64
        && !tz.is_empty()
        && tz.split('/').all(|p| !p.is_empty() && p.bytes().all(|c| c.is_ascii_alphanumeric() || b"_-+".contains(&c)))
        && tz.as_bytes()[0].is_ascii_uppercase()
}

async fn create_site(
    State(state): State<AppState>,
    caller: Caller,
    Path(tenant): Path<String>,
    Json(r): Json<CreateSiteRequest>,
) -> ApiResult<Json<SiteView>> {
    let acc = access(&state, &caller, &tenant).await?;
    acc.require_admin()?;
    let name = trimmed(&r.name, "name", 120)?;
    let timezone = checked_timezone(&r.timezone)?;
    let address = r.address.as_deref().map(|a| trimmed(a, "address", 200)).transpose()?;
    let id = state.ids.uuid();
    let now = state.clock.now();
    let mut tx = tenant_tx(&state.pool, acc.tenant).await?;
    sqlx::query("insert into sites (id, tenant_id, name, timezone, address, created_at) values ($1, $2, $3, $4, $5, $6)")
        .bind(id)
        .bind(acc.tenant)
        .bind(&name)
        .bind(&timezone)
        .bind(&address)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    audit(&mut tx, acc.tenant, now, &acc.actor(), "site.create", &name).await?;
    collect_clock(&state, &mut tx, &acc, id, &timezone, now).await?;
    let org = load_org(&mut tx, now).await?;
    let view = org.site_view(org.site(id)?)?;
    tx.commit().await?;
    Ok(Json(view))
}

fn checked_timezone(tz: &str) -> ApiResult<String> {
    if valid_timezone(tz) {
        Ok(tz.to_string())
    } else {
        Err(ApiError::bad_request("timezone: an IANA zone name such as Europe/Copenhagen"))
    }
}

/// The ClockTimezone commissioning item, from the site's time zone.
async fn collect_clock(
    state: &AppState,
    tx: &mut crate::db::Tx,
    acc: &Access,
    site: Uuid,
    timezone: &str,
    now: chrono::DateTime<chrono::Utc>,
) -> ApiResult<()> {
    let value = serde_json::json!({ "timezone": timezone, "clock": "UTC from the cloud; devices keep UTC and convert for display" });
    collect(state, tx, acc, site, DataCategory::ClockTimezone, &site.to_string(), value, now).await
}

/// `PATCH .../sites/{site}`: correct the name, address or time zone.
async fn update_site(
    State(state): State<AppState>,
    caller: Caller,
    Path((tenant, site)): Path<(String, String)>,
    Json(r): Json<UpdateSiteRequest>,
) -> ApiResult<Json<SiteView>> {
    let acc = access(&state, &caller, &tenant).await?;
    acc.require_admin()?;
    let site = uuid(&site, "site")?;
    let name = r.name.as_deref().map(|n| trimmed(n, "name", 120)).transpose()?;
    let timezone = r.timezone.as_deref().map(checked_timezone).transpose()?;
    // An empty address clears it.
    let address = match r.address.as_deref().map(str::trim) {
        Some("") => Some(None),
        Some(a) => Some(Some(trimmed(a, "address", 200)?)),
        None => None,
    };
    let now = state.clock.now();
    let mut tx = tenant_tx(&state.pool, acc.tenant).await?;
    let before: (String, String) = sqlx::query_as("select name, timezone from sites where id = $1 for update")
        .bind(site)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| ApiError::not_found("site"))?;
    sqlx::query(
        "update sites set name = coalesce($2, name), timezone = coalesce($3, timezone), \
         address = case when $4 then $5 else address end where id = $1",
    )
    .bind(site)
    .bind(&name)
    .bind(&timezone)
    .bind(address.is_some())
    .bind(address.clone().flatten())
    .execute(&mut *tx)
    .await?;
    let changed: Vec<&str> = [("name", name.is_some()), ("address", address.is_some()), ("timezone", timezone.is_some())]
        .into_iter()
        .filter_map(|(f, c)| c.then_some(f))
        .collect();
    audit(&mut tx, acc.tenant, now, &acc.actor(), "site.update", &format!("{} ({})", name.as_deref().unwrap_or(&before.0), changed.join(", "))).await?;
    // Stored times are UTC: a new time zone changes how they are shown, and the clock item.
    if let Some(tz) = timezone.filter(|tz| *tz != before.1) {
        collect_clock(&state, &mut tx, &acc, site, &tz, now).await?;
    }
    let org = load_org(&mut tx, now).await?;
    let view = org.site_view(org.site(site)?)?;
    tx.commit().await?;
    Ok(Json(view))
}

async fn site_view(
    State(state): State<AppState>,
    caller: Caller,
    Path((tenant, site)): Path<(String, String)>,
) -> ApiResult<Json<SiteView>> {
    let acc = access(&state, &caller, &tenant).await?;
    acc.require_reader()?;
    let org = org(&state, &acc).await?;
    Ok(Json(org.site_view(org.site(uuid(&site, "site")?)?)?))
}

async fn create_unit(
    State(state): State<AppState>,
    caller: Caller,
    Path((tenant, site)): Path<(String, String)>,
    Json(r): Json<CreateUnitRequest>,
) -> ApiResult<Json<UnitView>> {
    let acc = access(&state, &caller, &tenant).await?;
    acc.require_admin()?;
    let site = uuid(&site, "site")?;
    let name = trimmed(&r.name, "name", 80)?;
    let id = state.ids.uuid();
    let now = state.clock.now();
    let mut tx = tenant_tx(&state.pool, acc.tenant).await?;
    sqlx::query("insert into units (id, tenant_id, site_id, name, created_at) values ($1, $2, $3, $4, $5)")
        .bind(id)
        .bind(acc.tenant)
        .bind(site)
        .bind(&name)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    audit(&mut tx, acc.tenant, now, &acc.actor(), "unit.create", &name).await?;
    tx.commit().await?;
    Ok(Json(UnitView { id: id.to_string(), name, apartments: Vec::new() }))
}

async fn create_apartments(
    State(state): State<AppState>,
    caller: Caller,
    Path((tenant, unit)): Path<(String, String)>,
    Json(r): Json<CreateApartmentsRequest>,
) -> ApiResult<Json<Vec<ApartmentView>>> {
    let acc = access(&state, &caller, &tenant).await?;
    acc.require_admin()?;
    let unit = uuid(&unit, "unit")?;
    if r.labels.is_empty() || r.labels.len() > MAX_APARTMENTS_PER_REQUEST {
        return Err(ApiError::bad_request(format!("1-{MAX_APARTMENTS_PER_REQUEST} apartments per request")));
    }
    if !r.site_model_ids.is_empty() && r.site_model_ids.len() != r.labels.len() {
        return Err(ApiError::bad_request("siteModelIds: none, or one per label"));
    }
    let model_ids = r.site_model_ids.iter().map(|m| trimmed(m, "site model id", 64)).collect::<ApiResult<Vec<_>>>()?;
    let now = state.clock.now();
    let mut tx = tenant_tx(&state.pool, acc.tenant).await?;
    let site: Uuid = sqlx::query_scalar("select site_id from units where id = $1")
        .bind(unit)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| ApiError::not_found("unit"))?;
    let start: i32 = sqlx::query_scalar("select coalesce(max(position), 0) from apartments where unit_id = $1")
        .bind(unit)
        .fetch_one(&mut *tx)
        .await?;
    let mut ids = Vec::new();
    for (i, label) in r.labels.iter().enumerate() {
        let label = trimmed(label, "apartment label", 80)?;
        let id = state.ids.uuid();
        sqlx::query(
            "insert into apartments (id, tenant_id, site_id, unit_id, label, position, created_at, site_model_id) \
             values ($1, $2, $3, $4, $5, $6, $7, $8)",
        )
        .bind(id)
        .bind(acc.tenant)
        .bind(site)
        .bind(unit)
        .bind(&label)
        .bind(start + 1 + i as i32)
        .bind(now)
        .bind(model_ids.get(i))
        .execute(&mut *tx)
        .await?;
        ids.push(id);
    }
    audit(&mut tx, acc.tenant, now, &acc.actor(), "apartments.create", &format!("{} in unit {unit}", ids.len())).await?;
    let org = load_org(&mut tx, now).await?;
    let views = ids.iter().map(|id| org.apartment_view(org.apartment(*id)?)).collect::<ApiResult<_>>()?;
    tx.commit().await?;
    Ok(Json(views))
}

async fn apartment_timeline(
    State(state): State<AppState>,
    caller: Caller,
    Path((tenant, apt)): Path<(String, String)>,
) -> ApiResult<Json<ApartmentTimeline>> {
    let acc = access(&state, &caller, &tenant).await?;
    acc.require_reader()?;
    let apt = uuid(&apt, "apartment")?;
    let mut tx = tenant_tx(&state.pool, acc.tenant).await?;
    let org = load_org(&mut tx, state.clock.now()).await?;
    let apartment = org.apartment_view(org.apartment(apt)?)?;
    let events = sqlx::query_as::<_, EvRow>(&format!(
        "select {EVENT_COLUMNS} from events where apartment_id = $1 order by at, id"
    ))
    .bind(apt)
    .fetch_all(&mut *tx)
    .await?;
    let alarms = episodes_where(&mut tx, &format!("apartment_id = '{apt}'")).await?;
    let breathing = breathing_of(&mut tx, apt).await?;
    let people = People::load(&mut tx).await?;
    tx.commit().await?;
    Ok(Json(ApartmentTimeline {
        apartment,
        events: events.iter().map(event_view).collect::<ApiResult<_>>()?,
        alarms: alarms.iter().map(|(a, c)| alarm_view(a, c, &people)).collect::<ApiResult<_>>()?,
        breathing,
    }))
}

async fn breathing_of(tx: &mut crate::db::Tx, apt: Uuid) -> ApiResult<Vec<BreathingPoint>> {
    let rows = sqlx::query_as::<_, BreathingRow>(
        "select b.apartment_id, d.serial, b.device_t, b.at, b.rate_bpm, b.quality from breathing b \
         join devices d on d.id = b.device_id where b.apartment_id = $1 order by b.at, b.id",
    )
    .bind(apt)
    .fetch_all(&mut **tx)
    .await?;
    Ok(rows
        .iter()
        .map(|b| BreathingPoint {
            device_t: MonoS::new(b.device_t),
            at: rfc3339(b.at),
            source: b.serial.clone(),
            rate_bpm: b.rate_bpm,
            quality: b.quality,
        })
        .collect())
}

async fn admit_resident(
    State(state): State<AppState>,
    caller: Caller,
    Path((tenant, apt)): Path<(String, String)>,
    Json(r): Json<AdmitResidentRequest>,
) -> ApiResult<Json<ResidentView>> {
    let acc = access(&state, &caller, &tenant).await?;
    acc.require_clinical()?;
    let apt = uuid(&apt, "apartment")?;
    let label = trimmed(&r.label, "label", 80)?;
    let now = state.clock.now();
    let mut tx = tenant_tx(&state.pool, acc.tenant).await?;
    let found: Option<Uuid> = sqlx::query_scalar("select id from apartments where id = $1").bind(apt).fetch_optional(&mut *tx).await?;
    found.ok_or_else(|| ApiError::not_found("apartment"))?;
    let id = state.ids.uuid();
    let row = sqlx::query_as::<_, ResidentRow>(
        "insert into residents (id, tenant_id, apartment_id, pseudonym, label, uses_walking_aid, fall_risk, admitted_at) \
         values ($1, $2, $3, $4, $5, $6, $7, $8) \
         returning id, apartment_id, pseudonym, label, uses_walking_aid, fall_risk, admitted_at",
    )
    .bind(id)
    .bind(acc.tenant)
    .bind(apt)
    .bind(state.ids.pseudonym())
    .bind(&label)
    .bind(r.uses_walking_aid)
    .bind(name(&r.fall_risk))
    .bind(now)
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| match ApiError::from(e) {
        c if c.status == StatusCode::CONFLICT => ApiError::conflict("the apartment already has a resident"),
        other => other,
    })?;
    audit(&mut tx, acc.tenant, now, &acc.actor(), "resident.admit", &format!("{} in apartment {apt}", row.pseudonym)).await?;
    let site: Uuid = sqlx::query_scalar("select site_id from apartments where id = $1").bind(apt).fetch_one(&mut *tx).await?;
    collect(
        &state, &mut tx, &acc, site, DataCategory::ResidentProfile, &row.id.to_string(),
        serde_json::json!({ "pseudonym": row.pseudonym, "usesWalkingAid": r.uses_walking_aid, "fallRisk": name(&r.fall_risk) }), now,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(resident_view(&row)?))
}

async fn discharge_resident(
    State(state): State<AppState>,
    caller: Caller,
    Path((tenant, res)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    let acc = access(&state, &caller, &tenant).await?;
    acc.require_clinical()?;
    let res = uuid(&res, "resident")?;
    let now = state.clock.now();
    let mut tx = tenant_tx(&state.pool, acc.tenant).await?;
    let p: Option<String> =
        sqlx::query_scalar("update residents set discharged_at = $1 where id = $2 and discharged_at is null returning pseudonym")
            .bind(now)
            .bind(res)
            .fetch_optional(&mut *tx)
            .await?;
    let p = p.ok_or_else(|| ApiError::not_found("resident"))?;
    sqlx::query("delete from memberships where tenant_id = $1 and resident_id = $2").bind(acc.tenant).bind(res).execute(&mut *tx).await?;
    audit(&mut tx, acc.tenant, now, &acc.actor(), "resident.discharge", &p).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---- maps -----------------------------------------------------------------

async fn import_floor_plan(
    State(state): State<AppState>,
    caller: Caller,
    Path((tenant, apt)): Path<(String, String)>,
    Json(r): Json<FloorPlanImport>,
) -> ApiResult<Json<MapVersionView>> {
    let acc = access(&state, &caller, &tenant).await?;
    let admin = acc.require_admin()?.clone();
    let apt = uuid(&apt, "apartment")?;
    let mut tx = tenant_tx(&state.pool, acc.tenant).await?;
    let found: Option<Uuid> = sqlx::query_scalar("select id from apartments where id = $1").bind(apt).fetch_optional(&mut *tx).await?;
    found.ok_or_else(|| ApiError::not_found("apartment"))?;
    let view = insert_map(
        &state, &mut tx, acc.tenant, apt, MapSource::FloorPlanImport, &r.format, &r.document,
        &actor_of(admin.id),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(view))
}

async fn map_document(
    State(state): State<AppState>,
    caller: Caller,
    Path((tenant, map)): Path<(String, String)>,
) -> ApiResult<Response> {
    let acc = access(&state, &caller, &tenant).await?;
    acc.require_reader()?;
    let map = uuid(&map, "map")?;
    let mut tx = tenant_tx(&state.pool, acc.tenant).await?;
    let doc: String = sqlx::query_scalar("select document from site_maps where id = $1")
        .bind(map)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| ApiError::not_found("map"))?;
    tx.commit().await?;
    Ok(([(header::CONTENT_TYPE, "application/json")], doc).into_response())
}

/// `POST .../maps/{map}/confirm`: staff's decision on every zone of a draft
/// map (`ConfirmMapRequest`, crate::zones): the accepted zones become the
/// version's confirmed zones, the rejected ones are deleted, and a zone with
/// no decision refuses the request. The body is read here, not by the JSON
/// extractor, so the shape from before decisions were required (no
/// `rejectedZoneIds`) gets a 400 that says so.
async fn confirm_map(
    State(state): State<AppState>,
    caller: Caller,
    Path((tenant, map)): Path<(String, String)>,
    Json(body): Json<serde_json::Value>,
) -> ApiResult<Json<MapVersionView>> {
    let acc = access(&state, &caller, &tenant).await?;
    let who = acc.require_clinical()?.clone();
    let r: ConfirmMapRequest = serde_json::from_value(body).map_err(|e| {
        ApiError::bad_request(format!(
            "a decision on every zone: zoneIds (accepted) and rejectedZoneIds (rejected) ({e}); \
             a page from before every zone needed a decision sends only zoneIds, so reload it"
        ))
    })?;
    let map = uuid(&map, "map")?;
    let now = state.clock.now();
    let mut tx = tenant_tx(&state.pool, acc.tenant).await?;
    let row = sqlx::query("select apartment_id, status, version from site_maps where id = $1 for update")
        .bind(map)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| ApiError::not_found("map"))?;
    if row.get::<String, _>("status") != "Draft" {
        return Err(ApiError::conflict("only a draft map can be confirmed"));
    }
    let apt: Uuid = row.get("apartment_id");
    let known: Vec<Uuid> =
        sqlx::query_scalar("select id from zones where map_id = $1 order by position").bind(map).fetch_all(&mut *tx).await?;
    let (keep, rejected) = crate::zones::decisions(&known, &r.zone_ids, &r.rejected_zone_ids)?;
    let kinds: Vec<(Uuid, String)> = sqlx::query_as("select id, kind from zones where map_id = $1 and id = any($2) order by position")
        .bind(map)
        .bind(&rejected)
        .fetch_all(&mut *tx)
        .await?;
    for (z, kind) in &kinds {
        audit(&mut tx, acc.tenant, now, &acc.actor(), crate::zones::ZONE_REJECT, &crate::zones::target(*z, kind, map)).await?;
    }
    sqlx::query("update zones set confirmed = true where map_id = $1 and id = any($2)").bind(map).bind(&keep).execute(&mut *tx).await?;
    // Every zone is decided (zones::decisions): the ones not confirmed are the rejected ones.
    sqlx::query("delete from zones where map_id = $1 and not confirmed").bind(map).execute(&mut *tx).await?;
    sqlx::query("update site_maps set status = 'Superseded' where apartment_id = $1 and status = 'Confirmed'")
        .bind(apt)
        .execute(&mut *tx)
        .await?;
    let m = sqlx::query_as::<_, MapRow>(&format!(
        "update site_maps set status = 'Confirmed', confirmed_at = $1, confirmed_by = $2 where id = $3 returning {MAP_COLUMNS}"
    ))
    .bind(now)
    .bind(who.id)
    .bind(map)
    .fetch_one(&mut *tx)
    .await?;
    let zones = sqlx::query_as::<_, ZoneRow>("select id, map_id, kind, label, polygon, confirmed from zones where map_id = $1 order by position")
        .bind(map)
        .fetch_all(&mut *tx)
        .await?;
    audit(
        &mut tx,
        acc.tenant,
        now,
        &acc.actor(),
        "map.confirm",
        &format!("apartment:{apt} v{} with {} zones, {} rejected", m.version, zones.len(), rejected.len()),
    )
    .await?;
    // The map-derived commissioning items, from this version (zones: the ones staff kept, each with
    // where it came from, read from the audit log).
    let (site, document): (Uuid, String) =
        sqlx::query_as("select a.site_id, m.document from site_maps m join apartments a on a.id = m.apartment_id where m.id = $1")
            .bind(map)
            .fetch_one(&mut *tx)
            .await?;
    let origins = crate::zones::origins(&mut tx, &zones.iter().map(|z| z.id).collect::<Vec<_>>()).await?;
    for (c, mut v) in crate::commissioning::map_items(&m.format, &document, m.id, m.version)? {
        if c == DataCategory::Zones {
            v["zones"] = serde_json::json!(zones
                .iter()
                .map(|z| serde_json::json!({
                    "id": z.id.to_string(),
                    "kind": z.kind,
                    "label": z.label,
                    "polygon": z.polygon,
                    "origin": origins.get(&z.id).copied().unwrap_or(ZoneOrigin::Proposed),
                }))
                .collect::<Vec<_>>());
        }
        // Ledger N-35 (interim): the review shows and decides only the zones, so only they are signed at
        // confirmation (by a confirmer who holds their sign-off role). The layout, furniture, care places
        // and robot map are recorded unsigned and wait for an admin's own sign-off.
        if c == DataCategory::Zones {
            collect(&state, &mut tx, &acc, site, c, &apt.to_string(), v, now).await?;
        } else {
            crate::commissioning::upsert(&mut tx, state.ids.uuid(), acc.tenant, site, c, &apt.to_string(), &v, &acc.actor(), None, now)
                .await?;
        }
    }
    // A new confirmed version: its exits and its rooms' step-downs are checked afresh (the apartment is
    // blocked until then).
    for c in crate::commissioning::MAP_VERSION_CHECKS {
        crate::commissioning::reopen(&mut tx, acc.tenant, site, apt, c, &acc.actor(), now).await?;
    }
    let people = People::load(&mut tx).await?;
    let view = map_view(&m, &zones, &crate::sensors::surveys(&mut tx, apt).await?, &people)?;
    device::record_map(&mut tx, acc.tenant, apt, &view, now).await?;
    tx.commit().await?;
    Ok(Json(view))
}

// ---- devices --------------------------------------------------------------

const DEVICE_COLUMNS: &str = "id, serial, kind, model, site_id, apartment_id, state, firmware, claimed_at, last_seen_at";

async fn list_devices(
    State(state): State<AppState>,
    caller: Caller,
    Path(tenant): Path<String>,
) -> ApiResult<Json<Vec<DeviceView>>> {
    let acc = access(&state, &caller, &tenant).await?;
    acc.require_reader()?;
    let now = state.clock.now();
    let mut tx = tenant_tx(&state.pool, acc.tenant).await?;
    let rows = sqlx::query_as::<_, DeviceRow>(&format!("select {DEVICE_COLUMNS} from devices order by kind, serial"))
        .fetch_all(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(rows.iter().map(|d| device_view(d, now)).collect::<ApiResult<_>>()?))
}

async fn claim_device(
    State(state): State<AppState>,
    caller: Caller,
    Path(tenant): Path<String>,
    Json(r): Json<ClaimDeviceRequest>,
) -> ApiResult<Json<DeviceView>> {
    let acc = access(&state, &caller, &tenant).await?;
    let admin = acc.require_admin()?.clone();
    let serial = r.serial.trim().to_ascii_uppercase();
    let site = uuid(&r.site_id, "site")?;
    let apartment = r.apartment_id.as_deref().map(|a| uuid(a, "apartment")).transpose()?;
    let now = state.clock.now();
    let reg = sqlx::query("select kind, model, claim_code_hash, failed_claims, tenant_id from device_registry where serial = $1")
        .bind(&serial)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(|| ApiError::not_found("device with this serial"))?;
    if reg.get::<Option<Uuid>, _>("tenant_id").is_some() {
        return Err(ApiError::conflict("this device is already claimed"));
    }
    if reg.get::<i32, _>("failed_claims") >= MAX_FAILED_CLAIMS {
        return Err(ApiError::too_many("too many wrong claim codes for this device; contact support"));
    }
    let ok = verify_secret_async(reg.get("claim_code_hash"), normalise_claim_code(&r.claim_code)).await;
    if !ok {
        sqlx::query("update device_registry set failed_claims = failed_claims + 1 where serial = $1")
            .bind(&serial)
            .execute(&state.pool)
            .await?;
        return Err(ApiError::forbidden("the claim code does not match this serial"));
    }
    let kind: String = reg.get("kind");
    match (kind.as_str(), apartment) {
        ("Gateway", Some(_)) => return Err(ApiError::bad_request("a gateway belongs to the site, not an apartment")),
        ("Gateway", None) => {}
        (_, None) => return Err(ApiError::bad_request("room nodes, robots and pendants belong to an apartment")),
        _ => {}
    }
    let mut tx = tenant_tx(&state.pool, acc.tenant).await?;
    let found: Option<Uuid> = sqlx::query_scalar("select id from sites where id = $1").bind(site).fetch_optional(&mut *tx).await?;
    found.ok_or_else(|| ApiError::not_found("site"))?;
    if let Some(a) = apartment {
        let s: Option<Uuid> = sqlx::query_scalar("select site_id from apartments where id = $1").bind(a).fetch_optional(&mut *tx).await?;
        if s != Some(site) {
            return Err(ApiError::bad_request("the apartment is not in this site"));
        }
    }
    let id = state.ids.uuid();
    // A new claim generation for the serial (staff commands carry it: the room node refuses an earlier owner's).
    let generation: i64 = sqlx::query_scalar(
        "update device_registry set tenant_id = $1, device_id = $2, claim_generation = claim_generation + 1 \
         where serial = $3 and tenant_id is null returning claim_generation",
    )
    .bind(acc.tenant)
    .bind(id)
    .bind(&serial)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| ApiError::conflict("this device is already claimed"))?;
    let row = sqlx::query_as::<_, DeviceRow>(&format!(
        "insert into devices (id, tenant_id, serial, kind, model, site_id, apartment_id, state, claimed_at, claimed_by, \
         claim_generation) values ($1, $2, $3, $4, $5, $6, $7, 'Claimed', $8, $9, $10) returning {DEVICE_COLUMNS}"
    ))
    .bind(id)
    .bind(acc.tenant)
    .bind(&serial)
    .bind(&kind)
    .bind(reg.get::<String, _>("model"))
    .bind(site)
    .bind(apartment)
    .bind(now)
    .bind(admin.id)
    .bind(generation)
    .fetch_one(&mut *tx)
    .await?;
    audit(&mut tx, acc.tenant, now, &acc.actor(), "device.claim", &format!("{serial} (claim {generation})")).await?;
    collect(
        &state, &mut tx, &acc, site, DataCategory::DeviceIds, &id.to_string(),
        serde_json::json!({ "serial": serial, "kind": kind, "model": row.model, "claimedWithLabelCode": true }), now,
    )
    .await?;
    let view = device_view(&row, now)?;
    record(&mut tx, acc.tenant, None, now, &LiveMessage::Device { device: view.clone() }).await?;
    tx.commit().await?;
    Ok(Json(view))
}

async fn retire_device(
    State(state): State<AppState>,
    caller: Caller,
    Path((tenant, dev)): Path<(String, String)>,
) -> ApiResult<Json<DeviceView>> {
    let acc = access(&state, &caller, &tenant).await?;
    acc.require_admin()?;
    let dev = uuid(&dev, "device")?;
    let now = state.clock.now();
    let mut tx = tenant_tx(&state.pool, acc.tenant).await?;
    let row = sqlx::query_as::<_, DeviceRow>(&format!(
        "update devices set state = 'Retired' where id = $1 and state <> 'Retired' returning {DEVICE_COLUMNS}"
    ))
    .bind(dev)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| ApiError::not_found("active device"))?;
    sqlx::query("update device_registry set credential_sha256 = null where serial = $1").bind(&row.serial).execute(&mut *tx).await?;
    audit(&mut tx, acc.tenant, now, &acc.actor(), "device.retire", &row.serial).await?;
    let view = device_view(&row, now)?;
    record(&mut tx, acc.tenant, None, now, &LiveMessage::Device { device: view.clone() }).await?;
    tx.commit().await?;
    Ok(Json(view))
}

// ---- events and alarms ----------------------------------------------------

async fn site_events(
    State(state): State<AppState>,
    caller: Caller,
    Path((tenant, site)): Path<(String, String)>,
) -> ApiResult<Json<Vec<EventView>>> {
    let acc = access(&state, &caller, &tenant).await?;
    acc.require_reader()?;
    let site = uuid(&site, "site")?;
    let mut tx = tenant_tx(&state.pool, acc.tenant).await?;
    let rows = sqlx::query_as::<_, EvRow>(&format!(
        "select * from (select {EVENT_COLUMNS} from events where site_id = $1 order by at desc, id desc limit $2) e order by at, id"
    ))
    .bind(site)
    .bind(MAX_EVENTS_LISTED)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(rows.iter().map(event_view).collect::<ApiResult<_>>()?))
}

async fn site_alarms(
    State(state): State<AppState>,
    caller: Caller,
    Path((tenant, site)): Path<(String, String)>,
) -> ApiResult<Json<Vec<AlarmView>>> {
    let acc = access(&state, &caller, &tenant).await?;
    acc.require_reader()?;
    let site = uuid(&site, "site")?;
    let mut tx = tenant_tx(&state.pool, acc.tenant).await?;
    let alarms = episodes_where(&mut tx, &format!("site_id = '{site}'")).await?;
    let people = People::load(&mut tx).await?;
    tx.commit().await?;
    Ok(Json(alarms.iter().map(|(a, c)| alarm_view(a, c, &people)).collect::<ApiResult<_>>()?))
}

/// A staff action: signed as a command for the room node that owns the
/// episode (crate::episodes) and answered 202. The node applies or refuses
/// it (the post-fall rule lives there, NICE QS86) and reports the episode;
/// the alarm shows the command on its way, then its answer.
async fn staff_command(
    state: &AppState,
    caller: &Caller,
    tenant: &str,
    alarm: &str,
    a: StaffAction,
) -> ApiResult<(StatusCode, Json<CommandQueued>)> {
    let acc = access(state, caller, tenant).await?;
    acc.require_responder()?;
    let alarm = uuid(alarm, "alarm")?;
    let now = state.clock.now();
    let action = a.action;
    let mut tx = tenant_tx(&state.pool, acc.tenant).await?;
    let row = crate::episodes::episode(&mut tx, alarm).await?;
    let (queued, new) = crate::episodes::queue(state, &mut tx, acc.tenant, &acc.actor(), &row, a).await?;
    if new {
        let target = format!("{alarm} command {}", queued.command_id);
        audit(&mut tx, acc.tenant, now, &acc.actor(), &format!("alarm.{}", action.name()), &target).await?;
        let people = People::load(&mut tx).await?;
        let (resident, view) = device::alarm_of(&mut tx, alarm, &people).await?;
        record(&mut tx, acc.tenant, resident, now, &LiveMessage::Alarm { alarm: view }).await?;
    }
    tx.commit().await?;
    Ok((StatusCode::ACCEPTED, Json(queued)))
}

fn command_id_of(body: Option<Json<StaffActionRequest>>) -> Option<String> {
    body.and_then(|Json(r)| r.command_id)
}

async fn ack_alarm(
    State(state): State<AppState>,
    caller: Caller,
    Path((t, a)): Path<(String, String)>,
    body: Option<Json<StaffActionRequest>>,
) -> ApiResult<(StatusCode, Json<CommandQueued>)> {
    let action = StaffAction { action: StaffActionKind::Acknowledge, post_fall: None, note: None, command_id: command_id_of(body) };
    staff_command(&state, &caller, &t, &a, action).await
}

async fn arrive_alarm(
    State(state): State<AppState>,
    caller: Caller,
    Path((t, a)): Path<(String, String)>,
    body: Option<Json<StaffActionRequest>>,
) -> ApiResult<(StatusCode, Json<CommandQueued>)> {
    let action = StaffAction { action: StaffActionKind::Arrive, post_fall: None, note: None, command_id: command_id_of(body) };
    staff_command(&state, &caller, &t, &a, action).await
}

async fn resolve_alarm(
    State(state): State<AppState>,
    caller: Caller,
    Path((t, a)): Path<(String, String)>,
    Json(r): Json<ResolveAlarmRequest>,
) -> ApiResult<(StatusCode, Json<CommandQueued>)> {
    let note = Some(trimmed(&r.note, "note", 200)?);
    let action = StaffAction { action: StaffActionKind::Resolve, post_fall: r.post_fall, note, command_id: r.command_id };
    staff_command(&state, &caller, &t, &a, action).await
}

// ---- family ---------------------------------------------------------------

async fn family_view(State(state): State<AppState>, caller: Caller, Path(tenant): Path<String>) -> ApiResult<Json<FamilyView>> {
    let acc = access(&state, &caller, &tenant).await?;
    let resident = match (acc.role, acc.resident) {
        (Some(MemberRole::Family), Some(r)) => r,
        _ => return Err(ApiError::forbidden("this page is for family members")),
    };
    let mut tx = tenant_tx(&state.pool, acc.tenant).await?;
    let org = load_org(&mut tx, state.clock.now()).await?;
    let r = org.residents.iter().find(|x| x.id == resident).ok_or_else(|| ApiError::not_found("resident"))?;
    let apt = org.apartment(r.apartment_id)?;
    let site = org.site(apt.site_id)?;
    let events = sqlx::query_as::<_, EvRow>(&format!(
        "select {EVENT_COLUMNS} from events where resident_id = $1 order by at, id"
    ))
    .bind(resident)
    .fetch_all(&mut *tx)
    .await?;
    let breathing = breathing_of(&mut tx, apt.id).await?;
    let episodes = episodes_where(&mut tx, &format!("resident_id = '{resident}'")).await?;
    tx.commit().await?;
    let view = org.apartment_view(apt)?;
    // Families see when care staff responded, never who or the notes.
    let calls = episodes
        .iter()
        .map(|(e, _)| {
            let a = alarm_view(e, &[], &People::default())?;
            Ok(FamilyCall {
                headline_kind: a.headline_kind,
                raised_at: a.raised_at,
                acknowledged_at: a.acknowledged_at,
                staff_arrived_at: a.staff_arrived_at,
                resolved_at: a.resolved_at,
            })
        })
        .collect::<ApiResult<_>>()?;
    Ok(Json(FamilyView {
        resident: resident_view(r)?,
        apartment_label: apt.label.clone(),
        site_name: site.name.clone(),
        last_state: view.last_state,
        events: events.iter().map(event_view).collect::<ApiResult<_>>()?,
        breathing,
        calls,
    }))
}

// ---- audit and live -------------------------------------------------------

async fn audit_log(State(state): State<AppState>, caller: Caller, Path(tenant): Path<String>) -> ApiResult<Json<Vec<AuditEntry>>> {
    let acc = access(&state, &caller, &tenant).await?;
    acc.require_admin()?;
    let mut tx = tenant_tx(&state.pool, acc.tenant).await?;
    let rows = sqlx::query("select id, at, actor, action, target from audit_log order by id desc limit 1000")
        .fetch_all(&mut *tx)
        .await?;
    // The rows name accounts by id; the admin sees the current member's name.
    let people = People::load(&mut tx).await?;
    tx.commit().await?;
    Ok(Json(
        rows.iter()
            .map(|r| AuditEntry {
                id: r.get::<i64, _>("id").to_string(),
                at: rfc3339(r.get("at")),
                actor: people.name(r.get::<&str, _>("actor")),
                action: r.get("action"),
                target: r.get("target"),
            })
            .collect(),
    ))
}

// ---- insights ---------------------------------------------------------------

/// `GET .../sites/{site}/status`: every apartment's latest status card from its room node.
async fn site_status(
    State(state): State<AppState>,
    caller: Caller,
    Path((tenant, site)): Path<(String, String)>,
) -> ApiResult<Json<Vec<ResidentStatusCard>>> {
    let acc = access(&state, &caller, &tenant).await?;
    acc.require_reader()?;
    let site = uuid(&site, "site")?;
    let mut tx = tenant_tx(&state.pool, acc.tenant).await?;
    let rows = sqlx::query(
        "select c.card from status_cards c join apartments a on a.id = c.apartment_id where a.site_id = $1 order by a.unit_id, a.position",
    )
    .bind(site)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(rows.iter().map(|r| Ok(serde_json::from_value(r.get("card"))?)).collect::<ApiResult<_>>()?))
}

async fn resident_insights(
    State(state): State<AppState>,
    caller: Caller,
    Path((tenant, res)): Path<(String, String)>,
) -> ApiResult<Json<ResidentInsightsView>> {
    let acc = access(&state, &caller, &tenant).await?;
    let res = uuid(&res, "resident")?;
    if acc.role == Some(MemberRole::Family) {
        if acc.resident != Some(res) {
            return Err(ApiError::forbidden("family members see their own resident only"));
        }
    } else {
        acc.require_reader()?;
    }
    let mut tx = tenant_tx(&state.pool, acc.tenant).await?;
    let view = crate::insights::resident_insights(&mut tx, res).await?;
    tx.commit().await?;
    Ok(Json(view))
}

async fn decide_suggestion(
    State(state): State<AppState>,
    caller: Caller,
    Path((tenant, id)): Path<(String, String)>,
    Json(r): Json<DecideSuggestionRequest>,
) -> ApiResult<Json<RiskSuggestion>> {
    let acc = access(&state, &caller, &tenant).await?;
    let who = acc.require_clinical()?.clone();
    if acc.role != Some(MemberRole::Nurse) {
        return Err(ApiError::forbidden("care-plan changes are decided by a nurse"));
    }
    let now = state.clock.now();
    let mut tx = tenant_tx(&state.pool, acc.tenant).await?;
    let (s, updated) = crate::insights::decide(&mut tx, acc.tenant, &id, r.accept, r.note, &acc.actor(), now).await?;
    if let Some(res) = updated {
        // The care plan changed: the resident profile item is re-collected, signed off by the deciding nurse.
        let site: Uuid = sqlx::query_scalar("select site_id from apartments where id = $1").bind(res.apartment_id).fetch_one(&mut *tx).await?;
        collect(
            &state, &mut tx, &acc, site, DataCategory::ResidentProfile, &res.id.to_string(),
            serde_json::json!({ "pseudonym": res.pseudonym, "usesWalkingAid": res.uses_walking_aid, "fallRisk": res.fall_risk,
                "changedBy": who.display_name, "suggestion": s.id }),
            now,
        )
        .await?;
    }
    tx.commit().await?;
    Ok(Json(s))
}

// ---- commissioning --------------------------------------------------------

/// The role a category's sign-off needs ([`CategorySpec::sign_off`]).
fn may_sign(acc: &Access, c: DataCategory) -> bool {
    acc.account.is_some() && acc.role == Some(crate::commissioning::spec_of(c).sign_off)
}

/// Store an item supplied by the caller's action; signed off at once when
/// the caller holds the category's sign-off role.
#[allow(clippy::too_many_arguments)]
async fn collect(
    state: &AppState,
    tx: &mut crate::db::Tx,
    acc: &Access,
    site: Uuid,
    c: DataCategory,
    scope: &str,
    value: serde_json::Value,
    now: chrono::DateTime<chrono::Utc>,
) -> ApiResult<()> {
    let actor = acc.actor();
    let sign = may_sign(acc, c).then_some(actor.as_str());
    crate::commissioning::upsert(tx, state.ids.uuid(), acc.tenant, site, c, scope, &value, &actor, sign, now).await
}

async fn commissioning_view(
    State(state): State<AppState>,
    caller: Caller,
    Path((tenant, site)): Path<(String, String)>,
) -> ApiResult<Json<CommissioningView>> {
    let acc = access(&state, &caller, &tenant).await?;
    acc.require_reader()?;
    let site = uuid(&site, "site")?;
    let mut tx = tenant_tx(&state.pool, acc.tenant).await?;
    let org = load_org(&mut tx, state.clock.now()).await?;
    org.site(site)?;
    let exit = name(&ZoneKind::ApartmentExit);
    let exit_zones: Vec<Uuid> = org.zones.iter().filter(|z| z.kind == exit).map(|z| z.id).collect();
    let origins = crate::zones::origins(&mut tx, &exit_zones).await?;
    let rooms = crate::stepdowns::confirmed_rooms(&mut tx).await?;
    tx.commit().await?;
    let exits = org
        .apartments
        .iter()
        .filter(|a| a.site_id == site)
        .map(|a| crate::exits::view(&org, a, &origins))
        .collect::<ApiResult<_>>()?;
    let step_downs = org.apartments.iter().filter(|a| a.site_id == site).map(|a| crate::stepdowns::view(&org, a, &rooms)).collect();
    let items = org
        .items
        .iter()
        .filter(|i| i.site_id == site)
        .map(|i| crate::commissioning::item_view(i, &org.people))
        .collect::<ApiResult<_>>()?;
    let blockers = org
        .apartments
        .iter()
        .filter(|a| a.site_id == site)
        .map(|a| ApartmentBlockers { apartment_id: a.id.to_string(), missing: org.blockers(a) })
        .collect();
    Ok(Json(CommissioningView { site_id: site.to_string(), catalogue: crate::commissioning::catalogue(), items, blockers, exits, step_downs }))
}

async fn submit_item(
    State(state): State<AppState>,
    caller: Caller,
    Path((tenant, site)): Path<(String, String)>,
    Json(r): Json<SubmitItemRequest>,
) -> ApiResult<Json<CommissioningView>> {
    let acc = access(&state, &caller, &tenant).await?;
    acc.require_clinical()?;
    let site_id = uuid(&site, "site")?;
    let mut value: serde_json::Value = serde_json::from_str(&r.value)?;
    let now = state.clock.now();
    let mut tx = tenant_tx(&state.pool, acc.tenant).await?;
    let found: Option<Uuid> = sqlx::query_scalar("select id from sites where id = $1").bind(site_id).fetch_optional(&mut *tx).await?;
    found.ok_or_else(|| ApiError::not_found("site"))?;
    if r.category == DataCategory::ExitsConfirmed {
        // Against the apartment's confirmed map: stored with its doors as the zone rows hold them.
        value = crate::exits::checked(&mut tx, site_id, r.scope_id.trim(), value).await?;
    }
    if r.category == DataCategory::StepDownsConfirmed {
        // Against the apartment's confirmed map: every room of its document, in document order.
        value = crate::stepdowns::checked(&mut tx, site_id, r.scope_id.trim(), value).await?;
    }
    if r.category == DataCategory::CarePlaces {
        // Entered by staff for the apartment's confirmed map, its places in that map's rooms.
        value = crate::places::checked(&mut tx, site_id, r.scope_id.trim(), value).await?;
    }
    collect(&state, &mut tx, &acc, site_id, r.category, r.scope_id.trim(), value, now).await?;
    if r.category == DataCategory::SensorPlacement {
        crate::sensors::announce(&mut tx, acc.tenant, r.scope_id.trim(), now).await?;
    }
    tx.commit().await?;
    commissioning_view(State(state), caller, Path((tenant, site))).await
}

async fn sign_off_item(
    State(state): State<AppState>,
    caller: Caller,
    Path((tenant, item)): Path<(String, String)>,
) -> ApiResult<Json<CommissioningItemView>> {
    let acc = access(&state, &caller, &tenant).await?;
    acc.require_clinical()?;
    let item = uuid(&item, "item")?;
    let now = state.clock.now();
    let mut tx = tenant_tx(&state.pool, acc.tenant).await?;
    let (cat, value): (String, serde_json::Value) =
        sqlx::query_as("select category, value from commissioning_items where id = $1 and not superseded")
            .bind(item)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| ApiError::not_found("current commissioning item"))?;
    let c: DataCategory = crate::views::parse(&cat)?;
    if !may_sign(&acc, c) {
        return Err(ApiError::forbidden(format!("{cat} is signed off by a {:?}", crate::commissioning::spec_of(c).sign_off)));
    }
    if let Some(why) = crate::commissioning::sign_off_refusal(c, &value) {
        return Err(ApiError::conflict(why));
    }
    let row = sqlx::query_as::<_, crate::commissioning::ItemRow>(&format!(
        "update commissioning_items set signed_off_by = $1, signed_off_at = $2 where id = $3 and signed_off_by is null \
         returning {}",
        crate::commissioning::ITEM_COLUMNS
    ))
    .bind(acc.actor())
    .bind(now)
    .bind(item)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| ApiError::conflict("already signed off"))?;
    audit(&mut tx, acc.tenant, now, &acc.actor(), &format!("commissioning.signoff.{cat}"), &row.scope_id).await?;
    let people = People::load(&mut tx).await?;
    tx.commit().await?;
    Ok(Json(crate::commissioning::item_view(&row, &people)?))
}

#[derive(serde::Deserialize)]
struct ChangesQuery {
    #[serde(default)]
    after: i64,
}

/// `GET .../changes?after=<cursor>`: the tenant's changes after the cursor
/// (family members: their resident's only). `ETag` is the cursor reached;
/// a poll with `If-None-Match` equal to it and nothing new gets 304.
async fn changes(
    State(state): State<AppState>,
    caller: Caller,
    Path(tenant): Path<String>,
    axum::extract::Query(q): axum::extract::Query<ChangesQuery>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let acc = access(&state, &caller, &tenant).await?;
    let only_resident = match acc.role {
        Some(MemberRole::Family) => Some(acc.resident.ok_or_else(|| ApiError::forbidden("no resident"))?),
        _ => {
            acc.require_reader()?;
            None
        }
    };
    let mut tx = tenant_tx(&state.pool, acc.tenant).await?;
    let (oldest, newest): (Option<i64>, Option<i64>) =
        sqlx::query_as("select min(seq), max(seq) from changes").fetch_one(&mut *tx).await?;
    let newest = newest.unwrap_or(0);
    let reload = oldest.is_some_and(|o| q.after + 1 < o) || q.after > newest;
    let after = if reload { newest } else { q.after };
    let rows = sqlx::query("select seq, resident_id, message from changes where seq > $1 order by seq limit $2")
        .bind(after)
        .bind(crate::live::MAX_CHANGES_PER_POLL)
        .fetch_all(&mut *tx)
        .await?;
    tx.commit().await?;
    let cursor = rows.last().map_or(after, |r| r.get::<i64, _>("seq"));
    let more = cursor < newest;
    let etag = format!("W/\"{}-{cursor}\"", acc.tenant);
    let unchanged = rows.is_empty() && !reload;
    if unchanged && headers.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()) == Some(etag.as_str()) {
        return Ok((StatusCode::NOT_MODIFIED, [(header::ETAG, etag)]).into_response());
    }
    let mut messages = Vec::with_capacity(rows.len());
    for r in &rows {
        if let Some(res) = only_resident {
            if r.get::<Option<Uuid>, _>("resident_id") != Some(res) {
                continue;
            }
        }
        messages.push(serde_json::from_value::<LiveMessage>(r.get("message"))?);
    }
    Ok(([(header::ETAG, etag)], Json(ChangeFeed { cursor, reload, more, messages })).into_response())
}

/// Delete care data past each tenant's retention period (events, breathing,
/// robot status, resolved alarm episodes with their commands) and feed
/// entries past a day. Returns the number of rows deleted.
pub async fn purge_expired(pool: &sqlx::PgPool, now: chrono::DateTime<chrono::Utc>) -> ApiResult<u64> {
    let tenants = sqlx::query("select id, retention_days from tenants").fetch_all(pool).await?;
    let mut total = 0;
    for t in tenants {
        let id: Uuid = t.get("id");
        let cutoff = now - chrono::Duration::days(t.get::<i32, _>("retention_days") as i64);
        let mut tx = tenant_tx(pool, id).await?;
        for sql in [
            "delete from breathing where at < $1",
            "delete from robot_status where at < $1",
            "delete from events where at < $1",
            "delete from episodes where resolved_at < $1",
        ] {
            total += sqlx::query(sql).bind(cutoff).execute(&mut *tx).await?.rows_affected();
        }
        let feed_cutoff = now - chrono::Duration::hours(crate::live::FEED_RETENTION_H);
        total += sqlx::query("delete from changes where at < $1").bind(feed_cutoff).execute(&mut *tx).await?.rows_affected();
        // Invitations hold an e-mail address: gone a while after they were used, revoked or expired.
        let invite_cutoff = now - chrono::Duration::days(crate::invites::INVITE_KEEP_DAYS);
        total += sqlx::query("delete from invites where tenant_id = $1 and coalesce(accepted_at, revoked_at, expires_at) < $2")
            .bind(id)
            .bind(invite_cutoff)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        tx.commit().await?;
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_rules() {
        assert!(valid_slug("sunrise-care") && valid_slug("demo") && !valid_slug("-x") && !valid_slug("Sun"));
        assert!(valid_email("mai@home.example") && !valid_email("mai@home") && !valid_email("@x.dk"));
        assert!(valid_timezone("Europe/Copenhagen") && valid_timezone("UTC") && valid_timezone("America/Argentina/Buenos_Aires"));
        assert!(!valid_timezone("europe/x") && !valid_timezone("Europe//X") && !valid_timezone(""));
    }

    #[test]
    fn the_dummy_hash_is_a_valid_argon2id_hash() {
        assert!(argon2::PasswordHash::new(DUMMY_HASH).is_ok());
        assert!(!crate::auth::verify_secret(DUMMY_HASH, "anything"));
    }
}
