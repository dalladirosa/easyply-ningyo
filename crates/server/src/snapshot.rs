//! `GET /v1/snapshot`: the full `IslandSnapshot` the menu bar renders. One fetch
//! paints the island; `GET /v1/events` (SSE) keeps it current.

use crate::db::Db;
use crate::error::AppResult;
use crate::AppState;
use career_protocol::{
    ActivityItem, AgentState, AgentSummary, IslandSnapshot, Pipeline, Timestamp, TodayCounts,
    MOMENTUM_DAYS,
};
use sqlx::Row;
use std::sync::Arc;
use uuid::Uuid;

/// Build the island snapshot for `user`. Applications/approvals tables land in
/// M3+; until then those lists are empty and only the activity + counts fields
/// carry real data.
pub async fn get(state: &Arc<AppState>, user: Uuid) -> AppResult<IslandSnapshot> {
    let db = &state.db;

    let seq: i64 = sqlx::query_scalar("SELECT COALESCE(MAX(seq), 0) FROM events WHERE user_id = $1")
        .bind(user)
        .fetch_one(db)
        .await?;

    let agent = agent_summary(state, user).await?;

    let tz = user_tz(db, user).await?;
    let today = TodayCounts {
        approvals_pending: pending_approvals(db, user).await.unwrap_or(0),
        ..day_counts(db, user, &tz).await.unwrap_or_default()
    };

    let activity = recent_activity(db, user).await?;
    let latest = activity.first().cloned();

    Ok(IslandSnapshot {
        seq,
        generated_at: chrono::Utc::now(),
        demo: false,
        agent,
        today,
        latest,
        activity,
        approvals: Vec::new(),
        applications: crate::jobs::list_applications(db, user, 50).await?,
        pipeline: pipeline(db, user, &tz).await?,
    })
}

/// `preferences.policy.paused` (or autonomy=off): workers drain but skip new work.
pub async fn is_paused(db: &Db, user: Uuid) -> AppResult<bool> {
    Ok(agent_policy(db, user).await?.0)
}

/// Agent line for `/v1/agent/state` and the snapshot: paused wins, then any
/// running task names the state, else idle.
pub async fn agent_summary(state: &Arc<AppState>, user: Uuid) -> AppResult<AgentSummary> {
    let (paused, autonomy) = agent_policy(&state.db, user).await?;
    let running = crate::queue::running_kinds(&state.db, user).await.unwrap_or_default();
    let state_of = |kind: &str| match kind {
        k if k.starts_with("discovery") || k.starts_with("fetch_job") => AgentState::Searching,
        k if k.starts_with("evaluate") => AgentState::Evaluating,
        k if k.starts_with("prepare") => AgentState::Preparing,
        k if k.starts_with("submit") => AgentState::Submitting,
        _ => AgentState::Monitoring,
    };
    let (state, current) = if paused {
        (AgentState::Paused, None)
    } else if let Some(kind) = running.first() {
        (state_of(kind), Some(kind.clone()))
    } else {
        (AgentState::Idle, None)
    };
    Ok(AgentSummary { state, paused, autonomy, current })
}

pub async fn user_tz(db: &Db, user: Uuid) -> AppResult<String> {
    Ok(sqlx::query_scalar("SELECT tz FROM users WHERE id = $1")
        .bind(user)
        .fetch_optional(db)
        .await?
        .unwrap_or_else(|| "UTC".into()))
}

/// Board counts for the island line, bucketed in the user's timezone.
async fn day_counts(db: &Db, user: Uuid, tz: &str) -> AppResult<TodayCounts> {
    let discovered: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM applications a JOIN jobs j ON j.id = a.job_id \
         WHERE a.user_id = $1 AND a.status IN ('discovered','evaluated','shortlisted') \
         AND a.created_at AT TIME ZONE $2 >= (now() AT TIME ZONE $2)::date",
    )
    .bind(user)
    .bind(tz)
    .fetch_one(db)
    .await?;
    let submitted: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM applications WHERE user_id = $1 AND status = 'submitted' \
         AND updated_at AT TIME ZONE $2 >= (now() AT TIME ZONE $2)::date",
    )
    .bind(user)
    .bind(tz)
    .fetch_one(db)
    .await?;
    Ok(TodayCounts {
        discovered: discovered.max(0) as u32,
        submitted_confirmed: submitted.max(0) as u32,
        ..Default::default()
    })
}

/// The hover card's funnel and per-day submissions over the last `MOMENTUM_DAYS` local days.
async fn pipeline(db: &Db, user: Uuid, tz: &str) -> AppResult<Pipeline> {
    let row = sqlx::query(
        "SELECT \
           COUNT(*) FILTER (WHERE status IN ('submitted','unconfirmed')) AS applied, \
           COUNT(*) FILTER (WHERE status = 'assessment') AS assessment, \
           COUNT(*) FILTER (WHERE status = 'interview') AS interview, \
           COUNT(*) FILTER (WHERE status = 'offer') AS offer, \
           COUNT(*) FILTER (WHERE submitted_at IS NOT NULL) AS sent, \
           COUNT(*) FILTER (WHERE submitted_at IS NOT NULL \
             AND status IN ('assessment','interview','offer','rejected')) AS responded \
         FROM applications WHERE user_id = $1",
    )
    .bind(user)
    .fetch_one(db)
    .await?;
    let count = |col: &str| -> u32 { row.get::<i64, _>(col).max(0) as u32 };

    // `ago` is whole local days before today: 0 = today.
    let days = sqlx::query(
        "SELECT ((now() AT TIME ZONE $2)::date - (submitted_at AT TIME ZONE $2)::date) AS ago, \
                COUNT(*) AS n \
         FROM applications \
         WHERE user_id = $1 AND submitted_at IS NOT NULL \
           AND (submitted_at AT TIME ZONE $2)::date > (now() AT TIME ZONE $2)::date - $3 \
         GROUP BY 1",
    )
    .bind(user)
    .bind(tz)
    .bind(MOMENTUM_DAYS as i32)
    .fetch_all(db)
    .await?;
    let mut momentum = vec![0u32; MOMENTUM_DAYS];
    for r in days {
        let ago: i32 = r.get("ago");
        let n: i64 = r.get("n");
        if let Some(slot) = usize::try_from(ago)
            .ok()
            .and_then(|a| (MOMENTUM_DAYS - 1).checked_sub(a))
        {
            momentum[slot] = n.max(0) as u32;
        }
    }

    Ok(Pipeline {
        applied: count("applied"),
        assessment: count("assessment"),
        interview: count("interview"),
        offer: count("offer"),
        sent: count("sent"),
        responded: count("responded"),
        momentum,
    })
}

async fn agent_policy(db: &Db, user: Uuid) -> AppResult<(bool, String)> {
    let row: Option<serde_json::Value> = sqlx::query_scalar(
        "SELECT policy FROM preferences WHERE user_id = $1",
    )
    .bind(user)
    .fetch_optional(db)
    .await?;
    let policy = row.unwrap_or_default();
    let paused = policy.get("paused").and_then(|v| v.as_bool()).unwrap_or(false)
        || policy
            .get("autonomy")
            .and_then(|v| v.as_str())
            .map(|a| a == "off")
            .unwrap_or(false);
    let autonomy = policy
        .get("autonomy")
        .and_then(|v| v.as_str())
        .unwrap_or("copilot")
        .to_string();
    Ok((paused, autonomy))
}

/// Pending approvals are an M5 table; the count is best-effort until it exists.
async fn pending_approvals(_db: &Db, _user: Uuid) -> AppResult<u32> {
    Ok(0)
}

async fn recent_activity(db: &Db, user: Uuid) -> AppResult<Vec<ActivityItem>> {
    let rows = sqlx::query(
        "SELECT seq, kind, entity_kind, entity_id, payload, created_at \
         FROM events WHERE user_id = $1 ORDER BY seq DESC LIMIT 20",
    )
    .bind(user)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| {
            let kind: String = r.get("kind");
            let entity_kind: Option<String> = r.get("entity_kind");
            let entity_id: Option<String> = r.get("entity_id");
            let payload: serde_json::Value = r.get("payload");
            let at: Timestamp = r.get("created_at");
            let message = payload
                .get("message")
                .and_then(|m| m.as_str())
                .map(String::from)
                .unwrap_or_else(|| kind.clone());
            ActivityItem {
                id: r.get("seq"),
                at,
                kind,
                message,
                application_id: if entity_kind.as_deref() == Some("application") {
                    entity_id.and_then(|s| Uuid::parse_str(&s).ok())
                } else {
                    None
                },
            }
        })
        .collect())
}
