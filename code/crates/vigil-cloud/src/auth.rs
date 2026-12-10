//! Accounts, sessions and what a caller may do in a tenant.
//!
//! Passwords and claim codes are hashed with Argon2id at the crate's default
//! parameters (m = 19 MiB, t = 2, p = 1: the first configuration of the OWASP
//! Password Storage Cheat Sheet). Session tokens and device credentials are
//! 256-bit random values stored as SHA-256 digests.

use crate::error::{ApiError, ApiResult};
use crate::ids::{digest_eq, secret_token, sha256};
use crate::AppState;
use argon2::password_hash::rand_core::OsRng;
use argon2::password_hash::SaltString;
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier};
use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::http::HeaderMap;
use chrono::{DateTime, Duration, Utc};
use sqlx::Row;
use uuid::Uuid;
use vigil_contract::MemberRole;

/// A session lasts one night shift and its handover [D]: 12 h.
pub const SESSION_HOURS: i64 = 12;
/// [D] 12 characters (NIST SP 800-63B §3.1.1.2 requires at least 8).
pub const MIN_PASSWORD_CHARS: usize = 12;

pub fn hash_secret(secret: &str) -> String {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(secret.as_bytes(), &salt)
        .expect("argon2 with default parameters")
        .to_string()
}

pub fn verify_secret(hash: &str, secret: &str) -> bool {
    PasswordHash::new(hash).is_ok_and(|h| Argon2::default().verify_password(secret.as_bytes(), &h).is_ok())
}

/// Argon2 costs tens of milliseconds; keep it off the async workers.
pub async fn hash_secret_async(secret: String) -> String {
    tokio::task::spawn_blocking(move || hash_secret(&secret)).await.expect("hash task")
}

pub async fn verify_secret_async(hash: String, secret: String) -> bool {
    tokio::task::spawn_blocking(move || verify_secret(&hash, &secret)).await.expect("verify task")
}

#[derive(Clone, Debug)]
pub struct Account {
    pub id: Uuid,
    pub email: String,
    pub display_name: String,
}

/// Issue a session for `account`; returns the token (shown once) and its expiry.
pub async fn new_session(state: &AppState, account: Uuid) -> ApiResult<(String, DateTime<Utc>)> {
    let token = secret_token();
    let now = state.clock.now();
    let expires = now + Duration::hours(SESSION_HOURS);
    sqlx::query("insert into sessions (token_sha256, account_id, created_at, expires_at) values ($1, $2, $3, $4)")
        .bind(&sha256(token.as_bytes())[..])
        .bind(account)
        .bind(now)
        .bind(expires)
        .execute(&state.pool)
        .await?;
    Ok((token, expires))
}

pub async fn end_session(state: &AppState, token: &str) -> ApiResult<()> {
    sqlx::query("delete from sessions where token_sha256 = $1")
        .bind(&sha256(token.as_bytes())[..])
        .execute(&state.pool)
        .await?;
    Ok(())
}

pub fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers.get("authorization")?.to_str().ok()?.strip_prefix("Bearer ").map(str::trim)
}

/// Who is calling: an account with a live session, or nobody.
#[derive(Clone, Debug)]
pub struct Caller {
    pub account: Option<Account>,
}

impl FromRequestParts<AppState> for Caller {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        let Some(token) = bearer(&parts.headers) else {
            return Ok(Caller { account: None });
        };
        let digest = sha256(token.as_bytes());
        let row = sqlx::query(
            "select a.id, a.email, a.display_name, s.token_sha256 from sessions s join accounts a on a.id = s.account_id \
             where s.token_sha256 = $1 and s.expires_at > $2",
        )
        .bind(&digest[..])
        .bind(state.clock.now())
        .fetch_optional(&state.pool)
        .await?;
        let Some(row) = row else {
            return Err(ApiError::unauthorized("the session has expired or is unknown; sign in again"));
        };
        let stored: Vec<u8> = row.get("token_sha256");
        if !digest_eq(&stored, &digest) {
            return Err(ApiError::unauthorized("unknown session"));
        }
        Ok(Caller {
            account: Some(Account { id: row.get("id"), email: row.get("email"), display_name: row.get("display_name") }),
        })
    }
}

impl Caller {
    pub fn require_account(&self) -> ApiResult<&Account> {
        self.account.as_ref().ok_or_else(|| ApiError::unauthorized("sign in first"))
    }
}

/// The caller's standing in one tenant.
#[derive(Clone, Debug)]
pub struct Access {
    pub tenant: Uuid,
    pub slug: String,
    pub name: String,
    pub demo: bool,
    /// None: an anonymous reader of a demo tenant.
    pub role: Option<MemberRole>,
    /// For family members: their resident.
    pub resident: Option<Uuid>,
    pub account: Option<Account>,
}

/// The roles whose members answer calls in the staff app (its enrolment, `DataCategory::StaffApp`).
pub const RESPONDER_ROLES: [MemberRole; 3] = [MemberRole::Admin, MemberRole::Nurse, MemberRole::Carer];

/// How every stored record names a person: `account:<id>`, pseudonymous.
/// Names are resolved only when a view is read (`views::People`), so an erased
/// account leaves no email or name behind in the audit log or the care records.
pub fn actor_of(account: Uuid) -> String {
    format!("account:{account}")
}

impl Access {
    pub fn actor(&self) -> String {
        match &self.account {
            Some(a) => actor_of(a.id),
            None => "anonymous".into(),
        }
    }

    pub fn require_admin(&self) -> ApiResult<&Account> {
        match (self.role, &self.account) {
            (Some(MemberRole::Admin), Some(a)) => Ok(a),
            _ => Err(ApiError::forbidden("only an admin of this organisation can do this")),
        }
    }

    /// Admins, nurses and carers: answering calls (acknowledge, arrive, resolve).
    pub fn require_responder(&self) -> ApiResult<&Account> {
        match (self.role, &self.account) {
            (Some(MemberRole::Admin | MemberRole::Nurse | MemberRole::Carer), Some(a)) => Ok(a),
            _ => Err(ApiError::forbidden("only care staff of this organisation can do this")),
        }
    }

    /// Admins and nurses: clinical work (residents, maps and zones, care-plan
    /// items and suggestions). Carers answer calls but do not do this.
    pub fn require_clinical(&self) -> ApiResult<&Account> {
        match (self.role, &self.account) {
            (Some(MemberRole::Admin | MemberRole::Nurse), Some(a)) => Ok(a),
            _ => Err(ApiError::forbidden("only a nurse or an admin of this organisation can do this")),
        }
    }

    /// Organisation-wide reading: staff, and anyone for a demo tenant. Family
    /// members see only their resident's summary.
    pub fn require_reader(&self) -> ApiResult<()> {
        match self.role {
            Some(MemberRole::Admin | MemberRole::Nurse | MemberRole::Carer) => Ok(()),
            None if self.demo => Ok(()),
            _ => Err(ApiError::forbidden("family members see their resident's page only")),
        }
    }
}

/// Resolve `slug` for the caller. Tenants the caller is not a member of are
/// reported as not found (their existence is not disclosed), except demo
/// tenants, which anyone may read.
pub async fn access(state: &AppState, caller: &Caller, slug: &str) -> ApiResult<Access> {
    let row = sqlx::query("select id, slug, name, demo from tenants where slug = $1")
        .bind(slug)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(|| ApiError::not_found("organisation"))?;
    let tenant: Uuid = row.get("id");
    let demo: bool = row.get("demo");
    let mut access = Access {
        tenant,
        slug: row.get("slug"),
        name: row.get("name"),
        demo,
        role: None,
        resident: None,
        account: caller.account.clone(),
    };
    if let Some(account) = &caller.account {
        if let Some(m) = sqlx::query("select role, resident_id from memberships where tenant_id = $1 and account_id = $2")
            .bind(tenant)
            .bind(account.id)
            .fetch_optional(&state.pool)
            .await?
        {
            access.role = Some(crate::views::parse(m.get::<String, _>("role").as_str())?);
            access.resident = m.get("resident_id");
        }
    }
    if access.role.is_none() && !demo {
        return Err(ApiError::not_found("organisation"));
    }
    Ok(access)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_verify_only_with_the_right_value() {
        let h = hash_secret("correct horse battery");
        assert!(h.starts_with("$argon2id$"));
        assert!(verify_secret(&h, "correct horse battery"));
        assert!(!verify_secret(&h, "correct horse batterY"));
        assert!(!verify_secret("not a hash", "x"));
    }

    #[test]
    fn bearer_tokens_are_read_from_the_authorization_header() {
        let mut h = HeaderMap::new();
        assert_eq!(bearer(&h), None);
        h.insert("authorization", "Bearer abc".parse().unwrap());
        assert_eq!(bearer(&h), Some("abc"));
        h.insert("authorization", "Device abc".parse().unwrap());
        assert_eq!(bearer(&h), None);
    }
}
