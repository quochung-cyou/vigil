//! Alarm episodes as the room nodes record them, and the staff commands the
//! cloud signs for them.
//!
//! The room node runs the one lifecycle (vigil_care::episode on the node):
//! it opens, joins, escalates and resolves episodes and applies or refuses
//! staff actions; the post-fall rule (NICE QS86) lives there. The cloud
//! runs no alarm rules. It
//!
//! - keeps the latest record each node reported ([`store`]), with the
//!   stage, severity and headline after every report that moved them;
//! - signs each staff action as a command for the node that owns the
//!   episode ([`queue`]) with its command key ([`CommandSigner`], Ed25519
//!   over `node_command_signing_bytes`), numbered per node from 1;
//! - hands the site's gateway every command still waiting for its answer
//!   on each uplink ([`pending`]), expired ones too, so a node's sequence
//!   never waits behind a gap;
//! - records the answers: from the node's `CommandResult` ([`answer`]) or
//!   from the record itself (`appliedCommands`, `refused`).

use crate::db::Tx;
use crate::error::{ApiError, ApiResult};
use crate::views::{change_of, name, node_instant, EpisodeRow, EPISODE_COLUMNS};
use crate::AppState;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use base64::Engine;
use chrono::{DateTime, Utc};
use ring::signature::{Ed25519KeyPair, KeyPair};
use uuid::Uuid;
use vigil_contract::*;

/// The command key: its 32-byte Ed25519 seed, base64url (`vigil_cloud command-key`).
pub const SIGNING_KEY_ENV: &str = "VIGIL_COMMAND_SIGNING_KEY";
/// [D] A command is valid for 15 minutes after it is issued; a node that
/// gets it later answers `Stale`.
pub const COMMAND_TTL_MS: i64 = 15 * 60 * 1000;
/// [D] Commands handed to a gateway per uplink answer (the rest follow on the next).
pub const MAX_COMMANDS_PER_ACK: i64 = 256;

/// The cloud's command key. The room node image pins its public key; the
/// gateway relays commands but can neither forge nor alter them.
pub struct CommandSigner(Ed25519KeyPair);

impl std::fmt::Debug for CommandSigner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "CommandSigner(public {})", self.public_key_b64())
    }
}

impl CommandSigner {
    pub fn from_seed(seed: &[u8]) -> Result<Self, String> {
        if seed.len() != 32 {
            return Err(format!("the command key is a 32-byte Ed25519 seed, not {} bytes", seed.len()));
        }
        Ed25519KeyPair::from_seed_unchecked(seed).map(CommandSigner).map_err(|_| "not an Ed25519 seed".into())
    }

    pub fn from_seed_b64(seed: &str) -> Result<Self, String> {
        Self::from_seed(&B64.decode(seed.trim()).map_err(|_| format!("{SIGNING_KEY_ENV} is not base64url"))?)
    }

    /// The key from the environment; none when it is unset (staff actions then answer 503).
    pub fn from_env() -> Result<Option<Self>, String> {
        match std::env::var(SIGNING_KEY_ENV) {
            Ok(s) if !s.trim().is_empty() => Self::from_seed_b64(&s).map(Some),
            _ => Ok(None),
        }
    }

    /// A new key from the operating system's generator, with its seed to store.
    pub fn generate() -> (Self, String) {
        let seed = crate::ids::secret_token();
        (Self::from_seed_b64(&seed).expect("256 random bits are an Ed25519 seed"), seed)
    }

    /// The public key the node image pins, base64url.
    pub fn public_key_b64(&self) -> String {
        B64.encode(self.0.public_key().as_ref())
    }

    /// SHA-256 of the public key's 32 bytes, hex: how to name the key in a report.
    pub fn fingerprint(&self) -> String {
        crate::ids::sha256_hex(self.0.public_key().as_ref())
    }

    pub fn sign(&self, body: NodeCommandBody) -> NodeCommand {
        let sig = B64.encode(self.0.sign(&node_command_signing_bytes(&body)).as_ref());
        NodeCommand { body, sig }
    }
}

/// The head of the room node's list of accepted command keys
/// (code/crates/vigil-nodes/keys/cloud-command-keys.pub, embedded in the node image).
pub const KEY_LIST_HEADER: &str = "# Vigil Cloud staff-command signing keys the room node accepts.\n\
# Ed25519 public keys, base64url without padding; one per line.\n\
# During a rotation both the old and the new key are listed.\n\
# <key> <added YYYY-MM-DD> <note>\n";

/// `list` (the key list's text; empty for a new file) with `key` appended as
/// `<key> <date> <note>`, or None when it is listed already. Never removes a
/// line: an old key leaves the list in a later node image, once every node
/// accepts the new one.
pub fn add_to_key_list(list: &str, key: &str, date: &str, note: &str) -> Option<String> {
    let listed = list.lines().filter(|l| !l.trim_start().starts_with('#')).filter_map(|l| l.split_whitespace().next());
    if listed.into_iter().any(|k| k == key) {
        return None;
    }
    let mut out = if list.trim().is_empty() { KEY_LIST_HEADER.to_string() } else { list.to_string() };
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(&format!("{key}  {date}  {note}\n"));
    Some(out)
}

fn bad(what: &str) -> ApiError {
    ApiError::bad_request(format!("episode record: {what}"))
}

/// What a stored record must hold: its raising alerts and headlines, and
/// finite, non-negative times. The ingest refuses a record that fails it
/// before anything is written; `store` checks again.
pub fn check(e: &AlarmEpisode) -> ApiResult<()> {
    if e.raised.is_empty() || e.headlines.is_empty() {
        return Err(bad("an episode has its raising alerts and headlines"));
    }
    let times = [e.opened_t]
        .into_iter()
        .chain(e.raised.iter().chain(&e.headlines).map(|r| r.t))
        .chain([e.acknowledged_t, e.arrived_t, e.escalated_t, e.resolved_t].into_iter().flatten())
        .chain(e.responses.iter().map(|r| r.t))
        .chain(e.refused.iter().map(|r| r.t));
    for t in times.map(MonoS::secs) {
        if !(t.is_finite() && t >= 0.0) {
            return Err(bad("times are finite and not negative"));
        }
    }
    if e.resolved_t.is_some() != e.resolution.is_some() {
        return Err(bad("a resolved episode has its resolution"));
    }
    Ok(())
}

/// Store a record a room node reported (`UplinkBody::Episode`) in the
/// uplink message sent at node time `device_t` and wall time `at`: insert
/// it, or replace the earlier record of the same key, appending the change
/// it made. Commands the record answers are answered.
#[allow(clippy::too_many_arguments)]
pub async fn store(
    state: &AppState,
    tx: &mut Tx,
    tenant: Uuid,
    site: Uuid,
    apartment: Uuid,
    source: &str,
    record: &AlarmEpisode,
    device_t: MonoS,
    at: DateTime<Utc>,
) -> ApiResult<EpisodeRow> {
    check(record)?;
    if !device_t.secs().is_finite() {
        return Err(ApiError::bad_request("deviceT must be finite"));
    }
    let t0_ms = at.timestamp_millis() - (device_t.secs() * 1000.0).round() as i64;
    let change = change_of(record, at)?;
    let opened_at = node_instant(t0_ms, record.opened_t);
    let resolved_at = record.resolved_t.map(|t| node_instant(t0_ms, t));
    let nonce = format!("{:016x}", record.boot_nonce);
    let earlier: Option<(Uuid, serde_json::Value)> = sqlx::query_as(
        "select id, changes from episodes where source = $1 and boot = $2 and boot_nonce = $3 and node_id = $4 for update",
    )
    .bind(source)
    .bind(record.boot as i64)
    .bind(&nonce)
    .bind(record.id as i64)
    .fetch_optional(&mut **tx)
    .await?;
    let now = state.clock.now();
    let id = match earlier {
        Some((id, changes)) => {
            let mut changes: Vec<AlarmChange> = serde_json::from_value(changes)?;
            let moved = changes.last().is_none_or(|c| (c.stage, c.severity, c.headline_kind) != (change.stage, change.severity, change.headline_kind));
            if moved {
                changes.push(change);
            }
            sqlx::query(
                "update episodes set record = $2, t0_ms = $3, opened_at = $4, resolved_at = $5, changes = $6, updated_at = $7 where id = $1",
            )
            .bind(id)
            .bind(serde_json::to_value(record)?)
            .bind(t0_ms)
            .bind(opened_at)
            .bind(resolved_at)
            .bind(serde_json::to_value(&changes)?)
            .bind(now)
            .execute(&mut **tx)
            .await?;
            id
        }
        None => {
            let id = state.ids.uuid();
            sqlx::query(
                "insert into episodes (id, tenant_id, site_id, apartment_id, resident_id, source, boot, boot_nonce, node_id, record, \
                 t0_ms, opened_at, resolved_at, changes, updated_at) \
                 values ($1, $2, $3, $4, (select id from residents where apartment_id = $4 and discharged_at is null), $5, $6, $7, $8, \
                 $9, $10, $11, $12, $13, $14)",
            )
            .bind(id)
            .bind(tenant)
            .bind(site)
            .bind(apartment)
            .bind(source)
            .bind(record.boot as i64)
            .bind(&nonce)
            .bind(record.id as i64)
            .bind(serde_json::to_value(record)?)
            .bind(t0_ms)
            .bind(opened_at)
            .bind(resolved_at)
            .bind(serde_json::to_value([&change])?)
            .bind(now)
            .execute(&mut **tx)
            .await?;
            id
        }
    };
    answer_from_record(tx, id, record, at).await?;
    episode(tx, id).await
}

/// The commands a record answers: every id it applied, every refusal's id.
async fn answer_from_record(tx: &mut Tx, episode: Uuid, record: &AlarmEpisode, at: DateTime<Utc>) -> ApiResult<()> {
    let applied = serde_json::to_value(CommandOutcome::Applied)?;
    sqlx::query("update node_commands set outcome = $3, answered_at = $4 where episode_id = $1 and id = any($2) and outcome is null")
        .bind(episode)
        .bind(&record.applied_commands)
        .bind(&applied)
        .bind(at)
        .execute(&mut **tx)
        .await?;
    for r in &record.refused {
        let Some(id) = &r.command_id else { continue };
        let outcome = serde_json::to_value(CommandOutcome::Rejected { reason: r.reason.clone() })?;
        sqlx::query("update node_commands set outcome = $3, answered_at = $4 where episode_id = $1 and id = $2 and outcome is null")
            .bind(episode)
            .bind(id)
            .bind(&outcome)
            .bind(at)
            .execute(&mut **tx)
            .await?;
    }
    Ok(())
}

/// One stored episode by the cloud's id.
pub async fn episode(tx: &mut Tx, id: Uuid) -> ApiResult<EpisodeRow> {
    sqlx::query_as::<_, EpisodeRow>(&format!("select {EPISODE_COLUMNS} from episodes where id = $1"))
        .bind(id)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or_else(|| ApiError::not_found("alarm"))
}

/// The room node's answer to a command (`UplinkBody::CommandResult`) from
/// `device`. Returns the command's episode when the answer was new; a
/// command the node answered before, or one the cloud no longer holds
/// (the device was claimed again), changes nothing.
pub async fn answer(
    tx: &mut Tx,
    device: Uuid,
    id: &str,
    seq: u64,
    outcome: &CommandOutcome,
    at: DateTime<Utc>,
) -> ApiResult<Option<Uuid>> {
    Ok(sqlx::query_scalar(
        "update node_commands set outcome = $4, answered_at = $5 \
         where device_id = $1 and id = $2 and seq = $3 and outcome is null returning episode_id",
    )
    .bind(device)
    .bind(id)
    .bind(seq.min(i64::MAX as u64) as i64)
    .bind(serde_json::to_value(outcome)?)
    .bind(at)
    .fetch_optional(&mut **tx)
    .await?)
}

/// Every command for the site's room nodes still waiting for its answer, in (node, seq) order.
pub async fn pending(tx: &mut Tx, site: Uuid) -> ApiResult<Vec<NodeCommand>> {
    let rows: Vec<(serde_json::Value, String)> = sqlx::query_as(
        "select c.body, c.sig from node_commands c join devices d on d.id = c.device_id \
         where d.site_id = $1 and d.state <> 'Retired' and c.outcome is null order by d.serial, c.seq limit $2",
    )
    .bind(site)
    .bind(MAX_COMMANDS_PER_ACK)
    .fetch_all(&mut **tx)
    .await?;
    rows.into_iter().map(|(body, sig)| Ok(NodeCommand { body: serde_json::from_value(body)?, sig })).collect()
}

/// A staff action for the room node that owns an episode.
pub struct StaffAction {
    pub action: StaffActionKind,
    /// With Resolve: the post-fall checks (the node decides whether they are needed and complete).
    pub post_fall: Option<PostFallChecks>,
    /// With Resolve: the carer's note (kept in the cloud).
    pub note: Option<String>,
    /// The staff app's idempotency id (`valid_command_id`); a uuid when none is given.
    pub command_id: Option<String>,
}

/// Sign `action` on `episode` as a command for its room node and queue it
/// for the site's gateway; true when it is new. A retried request with the
/// same command id returns the same command.
pub async fn queue(
    state: &AppState,
    tx: &mut Tx,
    tenant: Uuid,
    actor: &str,
    episode: &EpisodeRow,
    a: StaffAction,
) -> ApiResult<(CommandQueued, bool)> {
    let signer = state.signer.as_deref().ok_or_else(|| {
        ApiError::unavailable(format!("staff commands are not configured on this service ({SIGNING_KEY_ENV})"))
    })?;
    let id = match a.command_id {
        Some(id) if valid_command_id(&id) => id,
        Some(_) => {
            return Err(ApiError::bad_request(format!("a command id is 1 to {MAX_COMMAND_ID_BYTES} printable ASCII characters")))
        }
        None => state.ids.uuid().to_string(),
    };
    let before: Option<(Uuid, String, i64, DateTime<Utc>)> =
        sqlx::query_as("select episode_id, action, seq, expires_at from node_commands where id = $1")
            .bind(&id)
            .fetch_optional(&mut **tx)
            .await?;
    if let Some((ep, action, seq, expires_at)) = before {
        if ep != episode.id || action != name(&a.action) {
            return Err(ApiError::conflict(format!("command id {id} is already used for another action")));
        }
        return Ok((CommandQueued { command_id: id, seq: seq as u64, expires_at: crate::clock::rfc3339(expires_at) }, false));
    }
    let (device, claim): (Uuid, i64) = sqlx::query_as("select id, claim_generation from devices where serial = $1 and state <> 'Retired'")
        .bind(&episode.source)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or_else(|| ApiError::conflict("the room node of this alarm is retired"))?;
    let seq: i64 = sqlx::query_scalar("update devices set command_seq = command_seq + 1 where id = $1 returning command_seq")
        .bind(device)
        .fetch_one(&mut **tx)
        .await?;
    let record = episode.record()?;
    let issued = state.clock.now();
    let expires_at = issued + chrono::Duration::milliseconds(COMMAND_TTL_MS);
    let cmd = signer.sign(NodeCommandBody {
        id: id.clone(),
        target: episode.source.clone(),
        claim: claim as u64,
        seq: seq as u64,
        episode: EpisodeKey { boot: record.boot, nonce: record.boot_nonce, id: record.id },
        action: a.action,
        post_fall: a.post_fall,
        actor: actor.to_string(),
        issued_at_ms: issued.timestamp_millis(),
        expires_at_ms: expires_at.timestamp_millis(),
    });
    sqlx::query(
        "insert into node_commands (tenant_id, id, episode_id, device_id, seq, action, body, sig, actor, note, issued_at, expires_at) \
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
    )
    .bind(tenant)
    .bind(&id)
    .bind(episode.id)
    .bind(device)
    .bind(seq)
    .bind(name(&a.action))
    .bind(serde_json::to_value(&cmd.body)?)
    .bind(&cmd.sig)
    .bind(actor)
    .bind(&a.note)
    .bind(issued)
    .bind(expires_at)
    .execute(&mut **tx)
    .await?;
    Ok((CommandQueued { command_id: id, seq: seq as u64, expires_at: crate::clock::rfc3339(expires_at) }, true))
}

#[cfg(test)]
mod tests {
    use super::*;
    use vigil_contract::node_command_vector as v;

    #[test]
    fn the_signer_signs_the_pinned_vector() {
        let seed: Vec<u8> = (0..32).map(|i| u8::from_str_radix(&v::SEED_HEX[2 * i..2 * i + 2], 16).unwrap()).collect();
        let s = CommandSigner::from_seed(&seed).unwrap();
        assert_eq!(s.public_key_b64(), v::PUBLIC_KEY_B64);
        assert_eq!(s.sign(v::body()).sig, v::SIG_B64);
        assert!(CommandSigner::from_seed(&seed[..31]).is_err());
        assert!(CommandSigner::from_seed_b64("not base64!").is_err());
        let (k, seed_b64) = CommandSigner::generate();
        assert_eq!(CommandSigner::from_seed_b64(&seed_b64).unwrap().public_key_b64(), k.public_key_b64());
        assert!(!format!("{k:?}").contains(&seed_b64), "Debug never shows the seed");
        assert_eq!(s.fingerprint().len(), 64);
    }

    #[test]
    fn the_key_list_only_grows() {
        let first = add_to_key_list("", "AAA", "2026-11-12", "initial").unwrap();
        assert!(first.starts_with(KEY_LIST_HEADER) && first.ends_with("AAA  2026-11-12  initial\n"));
        assert_eq!(add_to_key_list(&first, "AAA", "2026-11-13", "rotation"), None, "listed once");
        let both = add_to_key_list(&first, "BBB", "2026-12-01", "rotation").unwrap();
        assert!(both.starts_with(&first) && both.ends_with("BBB  2026-12-01  rotation\n"), "old keys stay");
        assert_eq!(add_to_key_list("# only a comment", "AAA", "d", "n").unwrap(), "# only a comment\nAAA  d  n\n");
    }
}
