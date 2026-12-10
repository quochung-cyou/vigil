//! `vigil_cloud places-audit`: how many signed-off care places items B31c's
//! reader ([`classify`]) reads as no places: values stored before
//! B31c (a classifier proposal or a free-form object) that a sign-off then
//! accepted, which still count as supplied (ledger N-51).
//!
//! Read-only twice over, on one connection that closes when the tool exits:
//! the session's transactions are made read-only first, then everything runs
//! in one `BEGIN READ ONLY` transaction, rolled back, so Postgres refuses any
//! write and nothing outlives the run. The role must see every tenant (the
//! owner; Neon's has BYPASSRLS): a role bound by row-level security sees no
//! tenant's items and is refused. Only counts are printed, never a value, a
//! name or an id; an error names its step and, from Postgres, only the
//! SQLSTATE (a server message can quote the user or a value).

use crate::places::{classify, Stored, CLASSIFIER_PROPOSAL, FREE_FORM};
use sqlx::{Connection, PgConnection};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;
use vigil_contract::DataCategory;

/// Issued first on the session.
pub const SESSION_READ_ONLY: &str = "set session characteristics as transaction read only";
/// The one transaction everything runs in.
pub const BEGIN: &str = "begin read only";
/// Inside it [D]: a lock queued behind a migration's gives up rather than hold others up.
const BOUNDS: [&str; 2] = ["set local lock_timeout = '5s'", "set local statement_timeout = '60s'"];

/// The counts the tool prints.
#[derive(Debug, PartialEq)]
pub struct Audit {
    /// Current (not superseded) signed-off CarePlaces items.
    pub signed_off: usize,
    /// Read as places staff entered (`Stored::Entered`).
    pub entered: usize,
    /// Read as a value stored before B31c, by the reader's reason (both reasons, 0 included).
    pub legacy: BTreeMap<&'static str, usize>,
    /// Read as no value any path stored (the reader's `Err`), by its message.
    pub unreadable: BTreeMap<String, usize>,
    /// Distinct apartments (scope ids) and tenants of the items not read as places.
    pub apartments: usize,
    pub tenants: usize,
}

impl Audit {
    /// The counts of `rows` (tenant, apartment, stored value), each read by `places::classify`.
    pub fn of(rows: impl IntoIterator<Item = (Uuid, String, serde_json::Value)>) -> Audit {
        let mut a = Audit {
            signed_off: 0,
            entered: 0,
            legacy: [(CLASSIFIER_PROPOSAL, 0), (FREE_FORM, 0)].into(),
            unreadable: BTreeMap::new(),
            apartments: 0,
            tenants: 0,
        };
        let (mut apartments, mut tenants) = (BTreeSet::new(), BTreeSet::new());
        for (tenant, apartment, value) in rows {
            a.signed_off += 1;
            match classify(&value) {
                Ok(Stored::Entered(_)) => {
                    a.entered += 1;
                    continue;
                }
                Ok(Stored::Legacy(why)) => *a.legacy.entry(why).or_default() += 1,
                Err(found) => *a.unreadable.entry(found).or_default() += 1,
            }
            apartments.insert(apartment);
            tenants.insert(tenant);
        }
        a.apartments = apartments.len();
        a.tenants = tenants.len();
        a
    }
}

impl std::fmt::Display for Audit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(f, "signed-off care places items (current): {}", self.signed_off)?;
        writeln!(f, "  read as places staff entered: {}", self.entered)?;
        writeln!(f, "  read as no places, stored before B31c: {}", self.legacy.values().sum::<usize>())?;
        for (why, n) in &self.legacy {
            writeln!(f, "    {why}: {n}")?;
        }
        writeln!(f, "  read as no value any path stored (the reader's error): {}", self.unreadable.values().sum::<usize>())?;
        for (found, n) in &self.unreadable {
            writeln!(f, "    {found}: {n}")?;
        }
        writeln!(f, "not read as places: {} apartments in {} tenants", self.apartments, self.tenants)
    }
}

/// What may be printed of `e`: its kind and, from Postgres, the SQLSTATE only.
pub fn printable(e: &sqlx::Error) -> String {
    match e {
        sqlx::Error::Database(d) => format!("refused by Postgres (SQLSTATE {})", d.code().as_deref().unwrap_or("none")),
        sqlx::Error::Io(io) => format!("i/o error ({:?})", io.kind()),
        sqlx::Error::Tls(_) => "TLS error".into(),
        sqlx::Error::Configuration(_) => "not a Postgres URL this client reads".into(),
        _ => "database driver error".into(),
    }
}

fn at(step: &'static str) -> impl Fn(sqlx::Error) -> String {
    move |e| format!("{step}: {}", printable(&e))
}

/// One connection to `url` (db::options), its session's transactions read-only.
pub async fn session(url: &str) -> Result<PgConnection, String> {
    let options = crate::db::options(url).map_err(at("reading the URL"))?;
    let mut conn = PgConnection::connect_with(&options).await.map_err(at("connecting"))?;
    sqlx::raw_sql(SESSION_READ_ONLY).execute(&mut conn).await.map_err(at("making the session read-only"))?;
    Ok(conn)
}

/// The counts, in one read-only transaction on `conn` (from [`session`]), rolled back.
pub async fn audit(conn: &mut PgConnection) -> Result<Audit, String> {
    let mut tx = conn.begin_with(BEGIN).await.map_err(at("beginning the read-only transaction"))?;
    for s in BOUNDS {
        sqlx::raw_sql(s).execute(&mut *tx).await.map_err(at("bounding the transaction"))?;
    }
    if crate::db::bound_by_rls(&mut *tx).await.map_err(at("reading the role"))? {
        return Err("this role is bound by row-level security and sees no tenant's items; connect as the owner".into());
    }
    let rows: Vec<(Uuid, String, serde_json::Value)> = sqlx::query_as(
        "select tenant_id, scope_id, value from commissioning_items \
         where category = $1 and not superseded and signed_off_by is not null",
    )
    .bind(crate::views::name(&DataCategory::CarePlaces))
    .fetch_all(&mut *tx)
    .await
    .map_err(at("reading the care places items"))?;
    tx.rollback().await.map_err(at("ending the transaction"))?;
    Ok(Audit::of(rows))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_error_prints_its_kind_never_its_text() {
        let io = sqlx::Error::Io(std::io::Error::new(std::io::ErrorKind::ConnectionRefused, "postgres://u:secret@db.example/x"));
        assert_eq!(printable(&io), "i/o error (ConnectionRefused)");
        let conf = sqlx::Error::Configuration("postgres://u:secret@db.example/x".into());
        assert_eq!(printable(&conf), "not a Postgres URL this client reads");
        let proto = sqlx::Error::Protocol("postgres://u:secret@db.example/x".into());
        assert_eq!(printable(&proto), "database driver error");
    }
}
