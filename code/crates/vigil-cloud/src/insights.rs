//! Insights in the cloud: each room node reports its resident's live status
//! card and every finished night (summary and sleep timeline, computed on
//! the node by vigil-insights); the cloud keeps them under its own resident
//! and apartment ids and computes, over the resident's nights, the common
//! behaviours and the care-plan suggestions staff apply or dismiss
//! (vigil-insights behaviour and risk, run here unchanged).

use crate::clock::rfc3339;
use crate::db::{audit, Tx};
use crate::error::{ApiError, ApiResult};
use crate::ids::sha256_hex;
use crate::views::{name, resident_view, ResidentRow};
use chrono::{DateTime, Utc};
use sqlx::Row;
use uuid::Uuid;
use vigil_contract::*;
use vigil_insights::behaviour::{self, BehaviourConfig};
use vigil_insights::risk::{self, RiskConfig};

/// The provenance of a cloud computation: the kind its inputs share (the
/// most conservative when they differ), the code, and each input's digest.
fn provenance(method: &str, nights: &[NightSummary]) -> Provenance {
    let kinds: Vec<ProvenanceKind> = nights.iter().map(|n| n.provenance.kind).collect();
    let kind = [ProvenanceKind::Truth, ProvenanceKind::Scripted, ProvenanceKind::Design]
        .into_iter()
        .find(|k| kinds.contains(k))
        .unwrap_or(ProvenanceKind::MeasuredInSim);
    Provenance {
        kind,
        method: format!("vigil-cloud {}: {method}", env!("CARGO_PKG_VERSION")),
        inputs: nights
            .iter()
            .map(|n| InputDigest {
                name: format!("night {}", n.night),
                sha256: sha256_hex(serde_json::to_string(n).expect("summary serialises").as_bytes()),
            })
            .collect(),
        notes: Vec::new(),
    }
}

/// Store a room node's status card for `apartment` (ids replaced by the cloud's).
pub async fn store_status(
    tx: &mut Tx,
    tenant: Uuid,
    apartment: Uuid,
    resident: Option<Uuid>,
    mut card: ResidentStatusCard,
    now: DateTime<Utc>,
) -> ApiResult<ResidentStatusCard> {
    card.apartment_id = apartment.to_string();
    card.resident_id = resident.map(|r| r.to_string()).unwrap_or_default();
    sqlx::query(
        "insert into status_cards (apartment_id, tenant_id, card, at) values ($1, $2, $3, $4) \
         on conflict (apartment_id) do update set card = excluded.card, at = excluded.at",
    )
    .bind(apartment)
    .bind(tenant)
    .bind(serde_json::to_value(&card)?)
    .bind(now)
    .execute(&mut **tx)
    .await?;
    Ok(card)
}

async fn nights_of(tx: &mut Tx, resident: Uuid) -> ApiResult<Vec<(NightSummary, SleepTimeline)>> {
    let rows = sqlx::query("select summary, timeline from night_reports where resident_id = $1 order by night")
        .bind(resident)
        .fetch_all(&mut **tx)
        .await?;
    rows.iter()
        .map(|r| {
            let s: NightSummary = serde_json::from_value(r.get("summary"))?;
            let t: SleepTimeline = serde_json::from_value(r.get("timeline"))?;
            Ok((s, t))
        })
        .collect()
}

async fn suggestions_of(tx: &mut Tx, resident: Uuid) -> ApiResult<Vec<RiskSuggestion>> {
    let rows = sqlx::query("select suggestion from risk_suggestions where resident_id = $1 order by created_at, id")
        .bind(resident)
        .fetch_all(&mut **tx)
        .await?;
    rows.iter().map(|r| Ok(serde_json::from_value(r.get("suggestion"))?)).collect()
}

async fn resident_row(tx: &mut Tx, resident: Uuid) -> ApiResult<ResidentRow> {
    Ok(sqlx::query_as::<_, ResidentRow>(
        "select id, apartment_id, pseudonym, label, uses_walking_aid, fall_risk, admitted_at from residents where id = $1",
    )
    .bind(resident)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or_else(|| ApiError::not_found("resident"))?)
}

/// Why a night report cannot be stored, if it cannot: the summary and the
/// timeline are of one night, dated YYYY-MM-DD. Checked by the ingest before
/// anything is written, and by `store_night`.
pub fn night_refusal(summary: &NightSummary, timeline: &SleepTimeline) -> Option<&'static str> {
    if summary.night != timeline.night {
        return Some("the summary and the timeline are of different nights");
    }
    if chrono::NaiveDate::parse_from_str(&summary.night, "%Y-%m-%d").is_err() {
        return Some("night: a date YYYY-MM-DD");
    }
    None
}

/// Store a finished night and, over all the resident's nights, make a new
/// care-plan suggestion when vigil-insights has one. Returns it, if any.
#[allow(clippy::too_many_arguments)]
pub async fn store_night(
    tx: &mut Tx,
    tenant: Uuid,
    apartment: Uuid,
    resident: Uuid,
    mut summary: NightSummary,
    mut timeline: SleepTimeline,
    now: DateTime<Utc>,
    actor: &str,
) -> ApiResult<Option<RiskSuggestion>> {
    let rid = resident.to_string();
    summary.resident_id = rid.clone();
    summary.apartment_id = apartment.to_string();
    timeline.resident_id = rid.clone();
    if let Some(why) = night_refusal(&summary, &timeline) {
        return Err(ApiError::bad_request(why));
    }
    sqlx::query(
        "insert into night_reports (tenant_id, apartment_id, resident_id, night, summary, timeline, at) \
         values ($1, $2, $3, $4, $5, $6, $7) \
         on conflict (resident_id, night) do update set summary = excluded.summary, timeline = excluded.timeline, at = excluded.at",
    )
    .bind(tenant)
    .bind(apartment)
    .bind(resident)
    .bind(&summary.night)
    .bind(serde_json::to_value(&summary)?)
    .bind(serde_json::to_value(&timeline)?)
    .bind(now)
    .execute(&mut **tx)
    .await
    .map_err(|e| match ApiError::from(e) {
        c if c.status == axum::http::StatusCode::BAD_REQUEST => ApiError::bad_request("night: a date YYYY-MM-DD"),
        other => other,
    })?;
    let nights: Vec<NightSummary> = nights_of(tx, resident).await?.into_iter().map(|(s, _)| s).collect();
    let history = suggestions_of(tx, resident).await?;
    let current: FallRisk = crate::views::parse(&resident_row(tx, resident).await?.fall_risk)?;
    let prov = provenance("vigil-insights risk::suggest over the resident's night reports", &nights);
    let Some(s) = risk::suggest(&rid, current, &nights, &history, &RiskConfig::default(), &BehaviourConfig::default(), prov) else {
        return Ok(None);
    };
    if history.iter().any(|h| h.id == s.id) {
        return Ok(None);
    }
    sqlx::query("insert into risk_suggestions (id, tenant_id, resident_id, suggestion, created_at) values ($1, $2, $3, $4, $5)")
        .bind(format!("{tenant}/{}", s.id))
        .bind(tenant)
        .bind(resident)
        .bind(serde_json::to_value(&s)?)
        .bind(now)
        .execute(&mut **tx)
        .await?;
    audit(tx, tenant, now, actor, "insights.suggestion", &s.id).await?;
    Ok(Some(s))
}

pub async fn resident_insights(tx: &mut Tx, resident: Uuid) -> ApiResult<ResidentInsightsView> {
    let r = resident_row(tx, resident).await?;
    let reports = nights_of(tx, resident).await?;
    let (nights, timelines): (Vec<NightSummary>, Vec<SleepTimeline>) = reports.into_iter().unzip();
    let behaviour = (!nights.is_empty()).then(|| {
        let prov = provenance("vigil-insights behaviour::summarise over the resident's night reports", &nights);
        behaviour::summarise(&resident.to_string(), &nights, &BehaviourConfig::default(), prov)
    });
    Ok(ResidentInsightsView {
        resident: resident_view(&r)?,
        nights,
        timelines,
        behaviour,
        suggestions: suggestions_of(tx, resident).await?,
    })
}

/// Staff apply or dismiss a suggestion. Applying changes the resident's
/// fall-risk level in the care plan. Returns the decided suggestion and,
/// when applied, the resident's new profile.
pub async fn decide(
    tx: &mut Tx,
    tenant: Uuid,
    suggestion_id: &str,
    accept: bool,
    note: Option<String>,
    by: &str,
    now: DateTime<Utc>,
) -> ApiResult<(RiskSuggestion, Option<ResidentRow>)> {
    let row = sqlx::query("select resident_id, suggestion from risk_suggestions where id = $1 for update")
        .bind(format!("{tenant}/{suggestion_id}"))
        .fetch_optional(&mut **tx)
        .await?
        .ok_or_else(|| ApiError::not_found("suggestion"))?;
    let resident: Uuid = row.get("resident_id");
    let mut s: RiskSuggestion = serde_json::from_value(row.get("suggestion"))?;
    let d = SuggestionDecision { suggestion_id: s.id.clone(), accept, by: by.into(), at: rfc3339(now), note };
    risk::decide(&mut s, &d).map_err(ApiError::conflict)?;
    sqlx::query("update risk_suggestions set suggestion = $1 where id = $2")
        .bind(serde_json::to_value(&s)?)
        .bind(format!("{tenant}/{suggestion_id}"))
        .execute(&mut **tx)
        .await?;
    audit(tx, tenant, now, by, if accept { "suggestion.apply" } else { "suggestion.dismiss" }, &s.id).await?;
    if !accept {
        return Ok((s, None));
    }
    let updated = sqlx::query_as::<_, ResidentRow>(
        "update residents set fall_risk = $1 where id = $2 and discharged_at is null \
         returning id, apartment_id, pseudonym, label, uses_walking_aid, fall_risk, admitted_at",
    )
    .bind(name(&s.proposed))
    .bind(resident)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or_else(|| ApiError::conflict("the resident has been discharged"))?;
    audit(tx, tenant, now, by, "resident.fallRisk", &format!("{} -> {}", updated.pseudonym, updated.fall_risk)).await?;
    Ok((s, Some(updated)))
}
